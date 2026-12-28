//! Moves the pill's window to another screen edge while it stays on screen.
//!
//! The window is one more spring, with the same feel as the page's `fly`. A new
//! destination in mid air only changes where it is heading.
use super::pill_position::{PillEdge, PillPlacement};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, WebviewWindow};

/// Mirrors `FEELS.fly` in `src/lib/pill/springs.ts`.
const OMEGA: f64 = 13.0;
const DAMPING: f64 = 0.86;
/// Between two moves where the window system does not say how often it draws.
const STEP: Duration = Duration::from_millis(8);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Spring {
    at: f64,
    speed: f64,
}

impl Spring {
    /// The exact solution, so a late step lands where the motion should be.
    fn advance(&mut self, to: f64, dt: f64) {
        let rate = OMEGA * (1.0 - DAMPING * DAMPING).sqrt();
        let decay = (-DAMPING * OMEGA * dt).exp();
        let (sin, cos) = (rate * dt).sin_cos();
        let ratio = DAMPING * OMEGA / rate;
        let x = self.at - to;
        let speed = self.speed;
        self.at = to + decay * ((cos + ratio * sin) * x + sin / rate * speed);
        self.speed = decay * (-OMEGA * OMEGA / rate * sin * x + (cos - ratio * sin) * speed);
    }

    fn arrived(&self, to: f64) -> bool {
        (self.at - to).abs() < 0.5 && self.speed.abs() < 8.0
    }
}

struct Flight {
    to: PillPlacement,
    /// Tells the thread that flies it apart from one whose flight was cancelled.
    id: u64,
}

static FLIGHT: Mutex<Option<Flight>> = Mutex::new(None);
static FLIGHTS: AtomicU64 = AtomicU64::new(0);

/// While the window is in the air, nothing else may place it.
#[cfg(target_os = "linux")]
pub(super) fn in_progress() -> bool {
    FLIGHT.lock().is_ok_and(|flight| flight.is_some())
}

/// Drops the flight, for a pill that is about to be placed from scratch.
pub(super) fn cancel() {
    if let Ok(mut flight) = FLIGHT.lock() {
        *flight = None;
    }
}

/// Changes where a flight is going. Returns false if there is none.
pub(super) fn head_for(to: PillPlacement) -> bool {
    FLIGHT.lock().is_ok_and(|mut flight| match flight.as_mut() {
        Some(flight) => {
            flight.to = to;
            true
        }
        None => false,
    })
}

pub(super) fn fly(app: &AppHandle, pill: &WebviewWindow, to: PillPlacement) {
    let Some(from) = current_position(pill) else {
        super::pill::put_pill_at(app, pill, to);
        return;
    };
    let id = {
        let Ok(mut flight) = FLIGHT.lock() else { return };
        // Whoever flies it already looks here before every step.
        if let Some(flight) = flight.as_mut() {
            flight.to = to;
            return;
        }
        let id = FLIGHTS.fetch_add(1, Ordering::Relaxed);
        *flight = Some(Flight { to, id });
        id
    };
    let (app, pill) = (app.clone(), pill.clone());
    tauri::async_runtime::spawn_blocking(move || {
        let mut clock = FrameClock::new(to);
        let mut x = Spring { at: f64::from(from[0]), speed: 0.0 };
        let mut y = Spring { at: f64::from(from[1]), speed: 0.0 };
        let mut placed = from;
        let mut before = Instant::now();
        loop {
            clock.wait();
            let now = Instant::now();
            let dt = (now - before).as_secs_f64().min(0.05);
            before = now;
            let to = {
                let Ok(mut flight) = FLIGHT.lock() else { return };
                let Some(target) = flight.as_ref().filter(|flight| flight.id == id).map(|flight| flight.to) else { return };
                x.advance(f64::from(target.x), dt);
                y.advance(f64::from(target.y), dt);
                if x.arrived(f64::from(target.x)) && y.arrived(f64::from(target.y)) {
                    *flight = None;
                    Some(target)
                } else {
                    None
                }
            };
            if let Some(to) = to {
                super::pill::put_pill_at(&app, &pill, to);
                return;
            }
            let next = [x.at.round() as i32, y.at.round() as i32];
            if next != placed {
                placed = next;
                move_to(&pill, next);
            }
        }
    });
}

/// One move per frame. More would only make the compositor drop frames, and fewer
/// would show as steps.
struct FrameClock {
    step: Duration,
    next: Instant,
}

impl FrameClock {
    fn new(_to: PillPlacement) -> Self {
        #[cfg(target_os = "linux")]
        let step = (super::pill_position::placement_backend() == super::pill_position::PlacementBackend::Hyprland)
            .then(|| crate::core::hyprland::logical_monitor_for_point(
                f64::from(_to.x + _to.width / 2),
                f64::from(_to.y + _to.height / 2),
            ))
            .flatten()
            .map_or(STEP, |monitor| Duration::from_secs_f64(1.0 / monitor.refresh));
        #[cfg(not(target_os = "linux"))]
        let step = STEP;
        Self { step, next: Instant::now() }
    }

    /// Counts from the last deadline, not from now, so small delays do not add up.
    fn wait(&mut self) {
        #[cfg(target_os = "windows")]
        if unsafe { windows::Win32::Graphics::Dwm::DwmFlush() }.is_ok() {
            return;
        }
        let now = Instant::now();
        self.next = (self.next + self.step).max(now);
        std::thread::sleep(self.next - now);
    }
}

#[cfg(target_os = "linux")]
fn current_position(pill: &WebviewWindow) -> Option<[i32; 2]> {
    use super::pill_position::{placement_backend, PlacementBackend};
    match placement_backend() {
        PlacementBackend::Hyprland => super::pill_pointer::window().map(|(_, at)| at),
        PlacementBackend::Native => native_position(pill),
        PlacementBackend::CompositorDecides => None,
    }
}

#[cfg(not(target_os = "linux"))]
fn current_position(pill: &WebviewWindow) -> Option<[i32; 2]> {
    native_position(pill)
}

/// In the units that `PillPlacement` uses on this platform.
fn native_position(pill: &WebviewWindow) -> Option<[i32; 2]> {
    let at = pill.outer_position().ok()?;
    if cfg!(target_os = "windows") {
        return Some([at.x, at.y]);
    }
    let at = at.to_logical::<f64>(pill.scale_factor().ok()?.max(0.1));
    Some([at.x.round() as i32, at.y.round() as i32])
}

fn move_to(pill: &WebviewWindow, [x, y]: [i32; 2]) {
    #[cfg(target_os = "linux")]
    if super::pill_position::placement_backend() == super::pill_position::PlacementBackend::Hyprland {
        if let Some((address, _)) = super::pill_pointer::window() {
            crate::core::hyprland::move_window(&address, x, y).ok();
            super::pill_pointer::move_note([x, y]);
        }
        return;
    }
    if cfg!(target_os = "windows") {
        pill.set_position(tauri::PhysicalPosition::new(x, y)).ok();
    } else {
        pill.set_position(tauri::LogicalPosition::new(x, y)).ok();
    }
}

/// Where a choice in Settings starts from: the edge the pill was last shown on.
pub(super) fn starting_edge(shown: &str, chosen: PillEdge) -> Option<PillEdge> {
    let shown = PillEdge::from_setting(shown);
    (shown != chosen).then_some(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(spring: &mut Spring, to: f64, dt: f64) -> (f64, f64) {
        let (mut most, mut time) = (f64::MIN, 0.0);
        while !spring.arrived(to) && time < 3.0 {
            spring.advance(to, dt);
            most = most.max(spring.at);
            time += dt;
        }
        (most, time)
    }

    #[test]
    fn it_arrives_quickly_and_stays_on_the_screen() {
        let mut spring = Spring { at: 0.0, speed: 0.0 };
        let (most, time) = settle(&mut spring, 900.0, 0.004);
        assert!(time < 0.8, "took {time}");
        // The capsule keeps 14 px to the edge of the screen.
        assert!(most - 900.0 < 9.0, "went {} too far", most - 900.0);
    }

    #[test]
    fn slow_steps_end_in_the_same_place() {
        let run = |dt: f64, steps: usize| {
            let mut spring = Spring { at: 0.0, speed: 0.0 };
            (0..steps).for_each(|_| spring.advance(500.0, dt));
            spring.at
        };
        assert!((run(0.004, 50) - run(0.02, 10)).abs() < 0.001);
    }

    #[test]
    fn a_new_choice_in_mid_air_keeps_the_speed() {
        let mut spring = Spring { at: 0.0, speed: 0.0 };
        (0..30).for_each(|_| spring.advance(500.0, 0.004));
        let before = spring;
        spring.advance(-500.0, 0.0001);
        assert!((spring.at - before.at).abs() < 0.5);
        assert!((spring.speed - before.speed).abs() < before.speed.abs() * 0.05);
        assert!(settle(&mut spring, -500.0, 0.004).1 < 1.0);
    }

    #[test]
    fn a_choice_that_changes_nothing_has_nowhere_to_fly_from() {
        assert_eq!(starting_edge("left", PillEdge::Left), None);
        assert_eq!(starting_edge("left", PillEdge::Top), Some(PillEdge::Left));
        assert_eq!(starting_edge("", PillEdge::Bottom), None);
    }
}
