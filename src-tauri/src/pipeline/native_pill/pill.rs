//! One pill: what it shows, how that moves, and what it asks for in return. It has
//! no window and no clock of its own, so a test can play a whole dictation through it.
use super::card::MAX_ROWS;
use super::controller::{Command, Controller, Host, Model, State, Update, View};
use super::engine::{Engine, Rest, Ruler, Said, Tones};
use super::layout::Button;

/// The working marks are named for this many dictations, then they speak for themselves.
const EXPLAINED_RUNS: u32 = 10;
/// How long each kind of model takes to load before the first measurement.
const TYPICAL_LOAD_MS: [f64; 2] = [2500.0, 5000.0];
/// Shorter waits are the end of a load that began while the user was speaking.
const LOAD_MS: std::ops::RangeInclusive<f64> = 300.0..=60_000.0;

/// What the pill remembers between two starts of Verenu.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Memory {
    /// Dictations so far, up to the number that are explained.
    pub(super) runs: u32,
    pub(super) all_steps: bool,
    pub(super) load_ms: [Option<f64>; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Effect {
    Rest(Rest),
    Command(Command),
    /// Nothing is on screen any more.
    Hidden,
    /// `Pill::memory` changed.
    Remember,
}

struct Stage {
    engine: Engine,
    memory: Memory,
    shown: State,
    /// What a screen reader calls the pill.
    label: String,
    out: Vec<Effect>,
}

impl Stage {
    /// Passes on what the engine reports. Returns whether the pill left for another edge.
    fn drain(&mut self) -> bool {
        let mut left = false;
        for said in self.engine.take_said() {
            self.out.push(match said {
                Said::Rest(rest) => Effect::Rest(rest),
                Said::Hidden => Effect::Hidden,
                Said::Edge { animate } => {
                    left = true;
                    Effect::Command(Command::Move { animate })
                }
            });
        }
        left
    }
}

impl Host for Stage {
    fn change(&mut self, now: f64, view: &View) -> bool {
        if view.state == State::Transcribing && self.shown.is_listening() && self.memory.runs < EXPLAINED_RUNS + 1 {
            self.memory.runs += 1;
            self.engine.explain = self.memory.runs <= EXPLAINED_RUNS;
            self.out.push(Effect::Remember);
        }
        self.shown = view.state;
        let audio = if view.state.is_listening() { view.audio.describe() } else { "" };
        let parts = ["Dictation", view.context.as_deref().unwrap_or_default(), audio];
        self.label = match view.state {
            State::Muted => view.message.clone(),
            _ => parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(". "),
        };
        self.engine.show(now, view);
        self.drain()
    }

    fn listen(&mut self) {
        self.engine.listen();
    }

    fn command(&mut self, command: Command) {
        self.out.push(Effect::Command(command));
    }

    fn expected_load(&self, model: Model) -> f64 {
        self.memory.load_ms[model as usize].filter(|ms| LOAD_MS.contains(ms)).unwrap_or(TYPICAL_LOAD_MS[model as usize])
    }

    fn remember_load(&mut self, model: Model, ms: f64) {
        if LOAD_MS.contains(&ms) {
            self.memory.load_ms[model as usize] = Some(ms.round());
            self.out.push(Effect::Remember);
        }
    }

    fn remember_all(&mut self, all: bool) {
        self.memory.all_steps = all;
        self.out.push(Effect::Remember);
    }
}

pub(super) struct Pill {
    controller: Controller,
    stage: Stage,
}

impl Pill {
    pub(super) fn new(memory: Memory, tones: Tones, ruler: Ruler) -> Self {
        let controller = Controller::new(memory.all_steps);
        let mut engine = Engine::new(&controller.view, tones, ruler);
        engine.explain = memory.runs <= EXPLAINED_RUNS;
        Self {
            controller,
            stage: Stage { engine, memory, shown: State::Idle, label: "Dictation".into(), out: Vec::new() },
        }
    }

    /// Shows the empty pill for the first time.
    pub(super) fn start(&mut self, now: f64) {
        self.stage.change(now, &self.controller.view);
    }

    pub(super) fn engine(&self) -> &Engine {
        &self.stage.engine
    }

    pub(super) fn memory(&self) -> &Memory {
        &self.stage.memory
    }

    pub(super) fn label(&self) -> &str {
        &self.stage.label
    }

    /// Whether the card lists every step now.
    pub(super) fn shows_all(&self) -> bool {
        self.controller.view.all
    }

    /// The pipeline state that the pill's replies belong to.
    pub(super) fn backend_state(&self) -> &str {
        &self.controller.backend_state
    }

    pub(super) fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.stage.out)
    }

    /// The engine can also find out on its own that the pill has to leave.
    fn settle(&mut self, now: f64) {
        if self.stage.drain() {
            self.controller.flew_away(now);
        }
    }

    pub(super) fn receive(&mut self, now: f64, update: Update) {
        self.controller.receive(now, &mut self.stage, update);
    }

    /// The microphone's loudness, one value per 10 ms, and whether a voice is in it.
    pub(super) fn hear(&mut self, now: f64, levels: &[f32], voice: Option<bool>, raw: f32) {
        self.stage.engine.hear(levels, voice);
        self.settle(now);
        self.controller.audio_level(now, &mut self.stage, raw);
    }

    pub(super) fn speech_detected(&mut self, now: f64) {
        self.controller.speech_detected(now, &mut self.stage);
    }

    pub(super) fn point(&mut self, now: f64, on: bool) {
        self.controller.point(now, on);
    }

    pub(super) fn capture_cleared(&mut self, now: f64) {
        self.controller.capture_cleared(now, &mut self.stage);
    }

    pub(super) fn press(&mut self, now: f64, button: Button) {
        let host = &mut self.stage;
        match button {
            Button::Dismiss => self.controller.dismiss(now, host),
            Button::Cancel => host.command(Command::Cancel),
            Button::Confirm => host.command(Command::Confirm),
            Button::Retry | Button::Resume | Button::Copy => self.controller.act(host),
            Button::More => self.controller.toggle_all(now, host),
            Button::Unmute => host.command(Command::Unmute),
            Button::Sign => {}
        }
    }

    pub(super) fn finished(&mut self, now: f64, command: &Command, worked: bool) {
        self.controller.finished(now, &mut self.stage, command, worked);
    }

    pub(super) fn set_tones(&mut self, now: f64, tones: Tones) {
        self.stage.engine.set_tones(tones);
        self.settle(now);
    }

    pub(super) fn set_ratio(&mut self, now: f64, ratio: f64) {
        self.stage.engine.set_ratio(ratio);
        self.settle(now);
    }

    pub(super) fn set_reduced(&mut self, now: f64, reduced: bool) {
        self.stage.engine.set_reduced(reduced);
        self.settle(now);
    }

    /// When `run_timers` has something to do next.
    pub(super) fn next_timer(&self) -> Option<f64> {
        [self.controller.next_timer(), self.stage.engine.next_timer()].into_iter().flatten().reduce(f64::min)
    }

    /// Runs everything that is due by `now`, in order.
    pub(super) fn run_timers(&mut self, now: f64) {
        // Bounded, so a mistake here can only make the pill late and never freeze Verenu.
        for _ in 0..64 {
            let Some(due) = self.next_timer().filter(|due| *due <= now) else { return };
            if self.controller.next_timer() == Some(due) {
                self.controller.fire(now, &mut self.stage);
            } else {
                self.stage.engine.fire();
                self.settle(now);
            }
        }
    }

    pub(super) fn tick(&mut self, now: f64) {
        self.stage.engine.tick(now);
        self.settle(now);
    }
}

const _: () = assert!(MAX_ROWS == 7, "the pill's window has room for seven rows");
