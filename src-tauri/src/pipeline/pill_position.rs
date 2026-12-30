//! Where the pill window goes. The window is one fixed transparent canvas that
//! never resizes: the capsule morphs inside it, so no state change waits for the
//! window manager. The canvas sits flush against the chosen edge of the work
//! area and the frontend draws the gap.
use crate::core::window_geometry::DesktopPoint;
use super::pill_window::PillWindow;

/// Holds the largest state (a seven line error) with room for motion.
pub(crate) const PILL_CANVAS_WIDTH: f64 = 400.0;
pub(crate) const PILL_CANVAS_HEIGHT: f64 = 200.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PillEdge {
    #[default]
    Bottom,
    Top,
    Left,
    Right,
}

impl PillEdge {
    pub(crate) fn from_setting(value: &str) -> Self {
        match value {
            "top" => Self::Top,
            "left" => Self::Left,
            "right" => Self::Right,
            _ => Self::Bottom,
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Bottom => "bottom",
            Self::Top => "top",
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// A monitor's usable area in the units its platform positions windows in:
/// physical pixels on Windows, logical points on macOS and Linux.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WorkArea {
    pub monitor_x: f64,
    pub monitor_y: f64,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// Units per CSS pixel. 1 where the platform positions in points.
    pub unit: f64,
    /// Device pixels per unit, for landing on the pixel grid.
    pub device_scale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PillPlacement {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Moves `value` to the nearest whole unit that also lands on a whole device
/// pixel, so the capsule is not resampled on a fractionally scaled monitor.
fn snap(value: f64, monitor_origin: f64, device_scale: f64) -> i32 {
    let base = value.round();
    if (device_scale - device_scale.round()).abs() < 0.001 {
        return base as i32;
    }
    (0..=6)
        .flat_map(|step| [base + f64::from(step), base - f64::from(step)])
        .find(|candidate| {
            let pixels = (candidate - monitor_origin) * device_scale;
            (pixels - pixels.round()).abs() < 0.01
        })
        .unwrap_or(base) as i32
}

pub(crate) fn placement_on_edge(area: WorkArea, edge: PillEdge) -> PillPlacement {
    let width = (PILL_CANVAS_WIDTH * area.unit).round();
    let height = (PILL_CANVAS_HEIGHT * area.unit).round();
    let center_x = area.x + (area.width - width) / 2.0;
    let center_y = area.y + (area.height - height) / 2.0;
    let snap_x = |x| snap(x, area.monitor_x, area.device_scale);
    let snap_y = |y| snap(y, area.monitor_y, area.device_scale);
    // The edge side stays exactly flush; only the free axis is snapped.
    let (x, y) = match edge {
        PillEdge::Bottom => (snap_x(center_x), (area.y + area.height - height).round() as i32),
        PillEdge::Top => (snap_x(center_x), area.y.round() as i32),
        PillEdge::Left => (area.x.round() as i32, snap_y(center_y)),
        PillEdge::Right => ((area.x + area.width - width).round() as i32, snap_y(center_y)),
    };
    PillPlacement { x, y, width: width as i32, height: height as i32 }
}

/// Tauri reports monitors in physical pixels. macOS and X11 position windows in
/// points, and converting with the monitor's own scale is what keeps the pill in
/// place when monitors with different scales sit side by side.
fn work_area_from_tauri(monitor: &tauri::Monitor) -> WorkArea {
    let scale = monitor.scale_factor().max(0.1);
    let divisor = if cfg!(target_os = "windows") { 1.0 } else { scale };
    let area = monitor.work_area();
    WorkArea {
        monitor_x: f64::from(monitor.position().x) / divisor,
        monitor_y: f64::from(monitor.position().y) / divisor,
        x: f64::from(area.position.x) / divisor,
        y: f64::from(area.position.y) / divisor,
        width: f64::from(area.size.width) / divisor,
        height: f64::from(area.size.height) / divisor,
        unit: scale / divisor,
        device_scale: divisor,
    }
}

fn tauri_work_area(
    pill: &PillWindow,
    target_point: Option<DesktopPoint>,
) -> Option<WorkArea> {
    let app = pill.app();
    target_point
        .and_then(|point| app.monitor_from_point(point.x, point.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())
        .or_else(|| app.available_monitors().ok()?.into_iter().next())
        .map(|monitor| work_area_from_tauri(&monitor))
}

/// `None` when the display server gives an app no way to place its own window.
pub(super) fn resolve_pill_placement(
    pill: &PillWindow,
    target_point: Option<DesktopPoint>,
    edge: PillEdge,
) -> Option<PillPlacement> {
    #[cfg(target_os = "linux")]
    let area = match placement_backend() {
        PlacementBackend::Hyprland => {
            let point = target_point.unwrap_or(DesktopPoint { x: f64::NAN, y: f64::NAN });
            crate::core::hyprland::logical_monitor_for_point(point.x, point.y).map(|monitor| WorkArea {
                monitor_x: monitor.x,
                monitor_y: monitor.y,
                x: monitor.work_x,
                y: monitor.work_y,
                width: monitor.work_width,
                height: monitor.work_height,
                unit: 1.0,
                device_scale: monitor.scale,
            })
        }
        PlacementBackend::Native => tauri_work_area(pill, target_point),
        PlacementBackend::CompositorDecides => None,
    }?;
    #[cfg(not(target_os = "linux"))]
    let area = tauri_work_area(pill, target_point)?;
    let placement = placement_on_edge(area, edge);
    if crate::system::logger::is_verbose() {
        log::debug!("pill placement: edge={} point={target_point:?} area={area:?} -> {placement:?}", edge.as_str());
    }
    Some(placement)
}

/// Who decides where the pill window lands. Windows and macOS always let the app place its own window.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlacementBackend {
    /// X11: the app positions its own window.
    Native,
    /// Hyprland places it for us over its IPC socket.
    Hyprland,
    /// Other Wayland compositors ignore a client's requested position.
    CompositorDecides,
}

#[cfg(target_os = "linux")]
pub(crate) fn placement_backend() -> PlacementBackend {
    linux_backend(
        std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some(),
        std::env::var_os("WAYLAND_DISPLAY").is_some(),
        std::env::var("GDK_BACKEND").ok().as_deref(),
    )
}

#[cfg(target_os = "linux")]
fn linux_backend(hyprland: bool, wayland: bool, gdk_backend: Option<&str>) -> PlacementBackend {
    let x11 = match gdk_backend.and_then(|value| value.split(',').next()) {
        Some("x11") => true,
        Some("wayland") => false,
        _ => !wayland,
    };
    if hyprland {
        PlacementBackend::Hyprland
    } else if x11 {
        PlacementBackend::Native
    } else {
        PlacementBackend::CompositorDecides
    }
}

fn differs(current: i32, desired: i32) -> bool {
    current.abs_diff(desired) > 1
}

/// Puts the window at `placement` if it is not already there.
pub(crate) fn apply_pill_placement(pill: &PillWindow, placement: PillPlacement) {
    #[cfg(all(native_pill, target_os = "windows"))]
    if let PillWindow::Native(native) = pill {
        native.place(placement);
        return;
    }

    #[cfg(target_os = "windows")]
    {
        use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};

        // Crossing to a monitor with another scale makes tao resize the window
        // to keep its logical size, so check the result once.
        for _ in 0..2 {
            let settled = pill.inner_size().is_ok_and(|size| {
                !differs(size.width as i32, placement.width) && !differs(size.height as i32, placement.height)
            }) && pill.outer_position().is_ok_and(|position| {
                !differs(position.x, placement.x) && !differs(position.y, placement.y)
            });
            if settled {
                return;
            }
            let Some(hwnd) = pill.page().and_then(|page| page.hwnd().ok()) else { return };
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    placement.x,
                    placement.y,
                    placement.width,
                    placement.height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }

    #[cfg(target_os = "linux")]
    if placement_backend() == PlacementBackend::Hyprland {
        // Placed after mapping, once the compositor exposes the window.
        return;
    }

    #[cfg(not(target_os = "windows"))]
    {
        let scale = pill.scale_factor().unwrap_or(1.0).max(0.1);
        let size = pill.inner_size().map(|size| size.to_logical::<f64>(scale));
        if !size.is_ok_and(|size| {
            !differs(size.width.round() as i32, placement.width)
                && !differs(size.height.round() as i32, placement.height)
        }) {
            pill.set_size(tauri::LogicalSize::new(placement.width, placement.height));
        }
        pill.set_position(tauri::LogicalPosition::new(placement.x, placement.y));
    }
}

/// Moves the mapped Hyprland window onto `placement`.
#[cfg(target_os = "linux")]
pub(super) fn place_hyprland_window(window: &crate::core::hyprland::ActiveWindow, placement: PillPlacement) {
    use crate::core::hyprland;
    if window.size != [placement.width, placement.height] {
        if let Err(error) = hyprland::resize_window(&window.address, placement.width, placement.height) {
            log::warn!("Linux pill resize failed: {error}");
        }
    }
    // Hyprland resizes around the window's origin, so position always follows size.
    if window.size != [placement.width, placement.height]
        || differs(window.at[0], placement.x)
        || differs(window.at[1], placement.y)
    {
        if let Err(error) = hyprland::move_window(&window.address, placement.x, placement.y) {
            log::warn!("Linux pill positioning failed: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(x: f64, y: f64, width: f64, height: f64, device_scale: f64) -> WorkArea {
        WorkArea { monitor_x: x, monitor_y: y, x, y, width, height, unit: 1.0, device_scale }
    }

    #[test]
    fn every_edge_is_flush_and_centered_on_the_other_axis() {
        let area = WorkArea { y: 26.0, height: 1054.0, ..points(0.0, 0.0, 1920.0, 1080.0, 1.0) };
        for (edge, x, y) in [
            (PillEdge::Bottom, 760, 880),
            (PillEdge::Top, 760, 26),
            (PillEdge::Left, 0, 453),
            (PillEdge::Right, 1520, 453),
        ] {
            assert_eq!(placement_on_edge(area, edge), PillPlacement { x, y, width: 400, height: 200 }, "{edge:?}");
        }
    }

    #[test]
    fn stays_inside_the_work_area_on_offset_and_negative_monitors() {
        for (x, y) in [(-2560.0, 300.0), (0.0, 1080.0), (1920.0, -1440.0)] {
            for scale in [1.0, 1.25, 1.5, 1.6, 2.0] {
                let area = points(x, y, 2560.0 / scale, 1440.0 / scale, scale);
                for edge in [PillEdge::Bottom, PillEdge::Top, PillEdge::Left, PillEdge::Right] {
                    let placed = placement_on_edge(area, edge);
                    assert!(f64::from(placed.x) >= x - 0.5 && f64::from(placed.y) >= y - 0.5, "{edge:?} {scale}");
                    assert!(f64::from(placed.x + placed.width) <= x + area.width + 0.5, "{edge:?} {scale}");
                    assert!(f64::from(placed.y + placed.height) <= y + area.height + 0.5, "{edge:?} {scale}");
                }
            }
        }
    }

    #[test]
    fn fractional_scales_land_on_whole_device_pixels() {
        // A 2560x1440 panel at 1.25 placed below a 1080p one.
        let placed = placement_on_edge(points(0.0, 1080.0, 2048.0, 1152.0, 1.25), PillEdge::Bottom);
        assert_eq!((placed.x, placed.y), (824, 2032));
        let offset = placement_on_edge(points(64.0, 0.0, 2048.0, 1152.0, 1.25), PillEdge::Top);
        let pixels = f64::from(offset.x - 64) * 1.25;
        assert_eq!(pixels, pixels.round());
        for scale in [1.25, 1.5, 1.6, 1.75] {
            let placed = placement_on_edge(points(0.0, 0.0, 2560.0 / scale, 1440.0 / scale, scale), PillEdge::Left);
            let pixels = f64::from(placed.y) * scale;
            assert!((pixels - pixels.round()).abs() < 0.01, "{scale}: {pixels}");
        }
    }

    #[test]
    fn physical_units_scale_the_canvas() {
        // Windows: a 150% monitor to the right of a 100% one.
        let area = WorkArea {
            monitor_x: 1920.0, monitor_y: 0.0, x: 1920.0, y: 0.0, width: 2880.0, height: 1728.0,
            unit: 1.5, device_scale: 1.0,
        };
        assert_eq!(
            placement_on_edge(area, PillEdge::Bottom),
            PillPlacement { x: 3060, y: 1428, width: 600, height: 300 }
        );
    }

    #[test]
    fn edges_round_trip_and_match_the_accepted_settings() {
        for value in crate::data::store::PILL_EDGE_OPTIONS {
            assert_eq!(PillEdge::from_setting(value).as_str(), *value);
        }
        assert_eq!(PillEdge::from_setting("unknown"), PillEdge::Bottom);
        assert_eq!(PillEdge::default().as_str(), crate::data::store::PILL_EDGE_OPTIONS[0]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_backend_only_claims_positions_it_can_set() {
        use PlacementBackend::*;
        assert_eq!(linux_backend(true, true, None), Hyprland);
        assert_eq!(linux_backend(false, true, None), CompositorDecides);
        assert_eq!(linux_backend(false, true, Some("x11")), Native);
        assert_eq!(linux_backend(false, false, None), Native);
        assert_eq!(linux_backend(false, true, Some("wayland,x11")), CompositorDecides);
    }
}
