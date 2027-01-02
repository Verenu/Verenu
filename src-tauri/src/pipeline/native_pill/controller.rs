use super::audio_status::{AudioStatus, Status};
use super::card::Step;
use crate::pipeline::pill_position::PillEdge;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    Idle, Recording, Handsfree, LoadingModel, Transcribing, Cleaning, Pasting, Done, Error, Cancelled, Interrupted,
    PasteFailed, Copied, ClipboardWarning,
    Muted, Unmuted,
}

impl State {
    pub(super) fn is_listening(self) -> bool {
        matches!(self, Self::Recording | Self::Handsfree)
    }

    pub(super) fn is_working(self) -> bool {
        matches!(self, Self::LoadingModel | Self::Transcribing | Self::Cleaning | Self::Pasting)
    }

    pub(super) fn is_about_muting(self) -> bool {
        matches!(self, Self::Muted | Self::Unmuted)
    }

    fn is_cancelled(self) -> bool {
        matches!(self, Self::Cancelled | Self::Interrupted)
    }

    fn stage(name: Option<&str>) -> Option<Self> {
        match name? {
            "transcribing" => Some(Self::Transcribing),
            "cleaning" => Some(Self::Cleaning),
            "pasting" => Some(Self::Pasting),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Model {
    Speech, Cleanup,
}

#[derive(Clone, Debug)]
pub(super) struct View {
    pub(super) state: State,
    pub(super) edge: PillEdge,
    pub(super) context: Option<String>,
    pub(super) app: bool,
    pub(super) cleanup: Option<String>,
    pub(super) message: String,
    pub(super) audio: Status,
    pub(super) trouble: bool,
    pub(super) copied: bool,
    pub(super) demo: bool,
    pub(super) monitor_scale: Option<f64>,
    pub(super) loading: Model,
    pub(super) load_ms: f64,
    pub(super) steps: Vec<Step>,
    pub(super) listening_since: f64,
    pub(super) working_since: f64,
    pub(super) open: bool,
    pub(super) all: bool,
}

#[derive(Clone, Debug, Default)]
pub(in crate::pipeline) struct Update {
    pub(in crate::pipeline) state: String,
    pub(in crate::pipeline) context: Option<String>,
    pub(in crate::pipeline) context_is_app: bool,
    pub(in crate::pipeline) cleanup: Option<String>,
    pub(in crate::pipeline) monitor_scale: Option<f64>,
    pub(in crate::pipeline) edge: PillEdge,
    pub(in crate::pipeline) message: Option<String>,
    pub(in crate::pipeline) stage: Option<String>,
    pub(in crate::pipeline) carried_ms: f64,
    pub(in crate::pipeline) steps: Vec<Step>,
    pub(in crate::pipeline) revision: u64,
    pub(in crate::pipeline) state_revision: u64,
    pub(in crate::pipeline) context_revision: u64,
    pub(in crate::pipeline) message_revision: u64,
    pub(in crate::pipeline) stage_revision: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Command {
    Hide { expected: String },
    Move { animate: bool },
    Confirm,
    Cancel,
    Retry,
    Resume,
    DismissCancelled,
    Copy,
    Unmute,
}

pub(super) trait Host {
    fn change(&mut self, now: f64, view: &View) -> bool;
    fn listen(&mut self);
    fn command(&mut self, command: Command);
    fn expected_load(&self, model: Model) -> f64;
    fn remember_load(&mut self, model: Model, ms: f64);
    fn remember_all(&mut self, all: bool);
}

const STAGE_MIN_MS: f64 = 400.0;
const TAP_DELAY_MS: f64 = 140.0;
const DONE_MS: f64 = 1100.0;
const COPIED_MS: f64 = 1500.0;
const UNMUTED_MS: f64 = 800.0;
const NOTICE_MS: f64 = 5000.0;
const ACTIONABLE_MS: f64 = 10_000.0;
const TROUBLE_MS: f64 = 2500.0;
const PREVIEW_VOICE_MS: f64 = 1300.0;
const OPEN_MS: f64 = 110.0;
const CLOSE_MS: f64 = 220.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Timer {
    Appear, Stage, Fail, Leave, Preview, Trouble, Point,
}
const TIMERS: [Timer; 7] = [Timer::Appear, Timer::Stage, Timer::Fail, Timer::Leave, Timer::Preview, Timer::Trouble, Timer::Point];

pub(super) struct Controller {
    pub(super) view: View,
    audio: AudioStatus,
    timers: [Option<f64>; TIMERS.len()],
    pub(super) backend_state: String,
    updates: u64,
    retry_began_at: u64,
    stage_shown_at: f64,
    next_stage: Option<State>,
    backend_stage: State,
    loading_since: f64,
    carried_ms: f64,
    held: bool,
    retrying: bool,
    leave_ms: f64,
    opens: bool,
    revisions: Option<[u64; 5]>,
}

impl Controller {
    pub(super) fn new(all: bool) -> Self {
        Self {
            view: View {
                state: State::Idle, edge: PillEdge::Bottom, context: None, app: false, cleanup: None, message: String::new(),
                audio: Status::Starting, trouble: false, copied: false, demo: false, monitor_scale: None,
                loading: Model::Speech, load_ms: 0.0, steps: Vec::new(), listening_since: 0.0, working_since: 0.0,
                open: false, all,
            },
            audio: AudioStatus::default(),
            timers: [None; TIMERS.len()],
            backend_state: "idle".into(),
            updates: 0,
            retry_began_at: 0,
            stage_shown_at: 0.0,
            next_stage: None,
            backend_stage: State::Transcribing,
            loading_since: 0.0,
            carried_ms: 0.0,
            held: false,
            retrying: false,
            leave_ms: 0.0,
            opens: false,
            revisions: None,
        }
    }

    fn set(&mut self, timer: Timer, at: f64) {
        self.timers[timer as usize] = Some(at);
    }

    fn clear(&mut self, timers: &[Timer]) {
        timers.iter().for_each(|timer| self.timers[*timer as usize] = None);
    }

    fn has(&self, timer: Timer) -> bool {
        self.timers[timer as usize].is_some()
    }

    fn change(&mut self, now: f64, host: &mut dyn Host) {
        if host.change(now, &self.view) {
            self.left_pointer(now);
        }
    }

    fn show(&mut self, now: f64, host: &mut dyn Host, state: State) {
        self.view.state = state;
        self.view.copied = false;
        self.change(now, host);
    }

    fn audio_changed(&mut self, now: f64, host: &mut dyn Host, status: Option<Status>) {
        let Some(status) = status else { return };
        self.view.audio = status;
        self.view.trouble = false;
        self.clear(&[Timer::Trouble]);
        if matches!(status, Status::Weak | Status::Unheard) {
            self.set(Timer::Trouble, now + TROUBLE_MS);
        }
        if self.view.state.is_listening() {
            self.change(now, host);
        }
    }

    fn leave_after(&mut self, now: f64, ms: f64) {
        self.leave_ms = ms;
        self.set(Timer::Leave, now + ms);
    }

    fn dismiss_now(&mut self, now: f64, host: &mut dyn Host) {
        let expected = std::mem::replace(&mut self.backend_state, "idle".into());
        self.leave(now, host);
        host.command(Command::Hide { expected });
    }

    fn leave(&mut self, now: f64, host: &mut dyn Host) {
        self.timers = [None; TIMERS.len()];
        let status = self.audio.stop();
        self.audio_changed(now, host, status);
        self.next_stage = None;
        self.view.context = None;
        self.view.app = false;
        self.view.cleanup = None;
        self.view.demo = false;
        self.view.steps.clear();
        self.view.open = false;
        self.held = false;
        self.retrying = false;
        if self.view.state != State::Idle {
            self.show(now, host, State::Idle);
        }
    }

    fn show_stage(&mut self, now: f64, host: &mut dyn Host, stage: State) {
        self.next_stage = None;
        self.stage_shown_at = now;
        self.show(now, host, stage);
    }

    fn on_stage(&mut self, now: f64, host: &mut dyn Host, stage: Option<&str>) {
        let Some(stage) = State::stage(stage).filter(|stage| self.view.state.is_working() && self.view.state != *stage) else {
            return;
        };
        let wait = STAGE_MIN_MS - (now - self.stage_shown_at);
        if self.view.state == State::LoadingModel || wait <= 0.0 {
            self.clear(&[Timer::Stage]);
            self.show_stage(now, host, stage);
            return;
        }
        self.next_stage = Some(stage);
        if !self.has(Timer::Stage) {
            self.set(Timer::Stage, now + wait);
        }
    }

    fn on_state(&mut self, now: f64, host: &mut dyn Host, incoming: &str) {
        let was_working = self.view.state.is_working();
        let listened = matches!(self.backend_state.as_str(), "recording" | "handsfree");
        self.backend_state = incoming.into();
        self.updates += 1;
        if !matches!(incoming, "recording" | "handsfree") {
            let status = self.audio.stop();
            self.audio_changed(now, host, status);
        } else if !listened {
            self.view.audio = Status::Starting;
            self.view.listening_since = now - self.carried_ms;
            let status = self.audio.start(now);
            self.audio_changed(now, host, status);
            host.listen();
        }
        self.clear(&[Timer::Appear, Timer::Leave, Timer::Preview, Timer::Fail]);
        if incoming != "processing" {
            if !matches!(incoming, "error" | "loading_local_model") {
                self.retrying = false;
            }
            self.clear(&[Timer::Stage]);
            self.next_stage = None;
        }
        self.view.demo = incoming == "preview";
        match incoming {
            "recording" if self.view.state == State::Idle || self.view.state.is_about_muting() => self.set(Timer::Appear, now + TAP_DELAY_MS),
            "recording" => self.show(now, host, State::Recording),
            "handsfree" => self.show(now, host, State::Handsfree),
            "muted" => self.show(now, host, State::Muted),
            "unmuted" => {
                self.clear(&[Timer::Point]);
                self.view.open = false;
                self.show(now, host, State::Unmuted);
                self.leave_after(now, UNMUTED_MS);
            }
            "processing" => {
                if !was_working {
                    self.view.working_since = now;
                }
                if self.view.state == State::LoadingModel {
                    host.remember_load(self.view.loading, now - self.loading_since);
                    self.show_stage(now, host, self.backend_stage);
                } else if !was_working {
                    self.show_stage(now, host, State::Transcribing);
                }
            }
            "loading_local_model" => {
                self.view.loading = if self.backend_stage == State::Cleaning { Model::Cleanup } else { Model::Speech };
                self.view.load_ms = host.expected_load(self.view.loading);
                self.loading_since = now;
                self.show(now, host, State::LoadingModel);
            }
            "preview" => {
                self.view.audio = Status::Healthy;
                self.view.context = None;
                self.show(now, host, State::Recording);
                self.set(Timer::Preview, now + PREVIEW_VOICE_MS);
            }
            "done" => {
                self.show(now, host, State::Done);
                self.leave_after(now, DONE_MS);
            }
            "error" => {
                let wait = if self.retrying && was_working { STAGE_MIN_MS - (now - self.stage_shown_at) } else { 0.0 };
                self.retrying = false;
                if wait > 0.0 {
                    self.set(Timer::Fail, now + wait);
                } else {
                    self.fail(now, host);
                }
            }
            "cancelled" => self.notice(now, host, State::Cancelled, ACTIONABLE_MS),
            "interrupted" => self.notice(now, host, State::Interrupted, ACTIONABLE_MS),
            "paste_failed" => self.notice(now, host, State::PasteFailed, ACTIONABLE_MS),
            "copied" => self.notice(now, host, State::Copied, NOTICE_MS),
            "clipboard_warning" => self.notice(now, host, State::ClipboardWarning, NOTICE_MS),
            _ => self.leave(now, host),
        }
    }

    fn fail(&mut self, now: f64, host: &mut dyn Host) {
        self.notice(now, host, State::Error, ACTIONABLE_MS);
    }

    fn notice(&mut self, now: f64, host: &mut dyn Host, state: State, ms: f64) {
        self.show(now, host, state);
        self.leave_after(now, ms);
    }

    pub(super) fn receive(&mut self, now: f64, host: &mut dyn Host, update: Update) {
        let news = [update.revision, update.message_revision, update.state_revision, update.context_revision, update.stage_revision];
        let seen = self.revisions;
        let is_new = |i: usize| seen.is_none_or(|seen| news[i] > seen[i]);
        if !is_new(0) {
            return;
        }
        self.revisions = Some(std::array::from_fn(|i| seen.map_or(news[i], |seen| seen[i].max(news[i]))));

        self.backend_stage = State::stage(update.stage.as_deref()).unwrap_or(State::Transcribing);
        self.carried_ms = update.carried_ms.max(0.0);
        if update.edge != self.view.edge && self.view.state == State::Idle && self.backend_state != "idle" {
            host.command(Command::Move { animate: false });
        }
        self.view.edge = update.edge;
        self.view.monitor_scale = update.monitor_scale.filter(|scale| (0.5..=8.0).contains(scale));

        let state = if update.state.is_empty() { "idle" } else { &update.state };
        if is_new(1) {
            self.view.message = update.message.unwrap_or_default();
        }
        if is_new(2) {
            self.on_state(now, host, state);
        }
        if is_new(3) && state != "idle" {
            self.view.context = update.context.map(|context| context.trim().to_string()).filter(|context| !context.is_empty());
            self.view.app = update.context_is_app;
        }
        if is_new(4) {
            self.on_stage(now, host, update.stage.as_deref());
        }
        if state != "idle" {
            self.view.steps = update.steps;
            self.view.cleanup = update.cleanup;
            self.change(now, host);
        }
    }

    pub(super) fn audio_level(&mut self, now: f64, host: &mut dyn Host, level: f32) {
        let status = self.audio.level(now, level);
        self.audio_changed(now, host, status);
    }

    pub(super) fn speech_detected(&mut self, now: f64, host: &mut dyn Host) {
        let status = self.audio.speech(now);
        self.audio_changed(now, host, status);
    }

    fn let_go(&mut self, now: f64) {
        if self.held && self.view.state != State::Unmuted && self.has(Timer::Leave) {
            let most = if self.view.state == State::Done { 900.0 } else { NOTICE_MS };
            self.leave_after(now, self.leave_ms.min(most));
        }
    }

    pub(super) fn point(&mut self, now: f64, on: bool) {
        if !on {
            self.let_go(now);
        }
        self.held = on;
        if self.view.open == on {
            self.clear(&[Timer::Point]);
        } else if self.view.state != State::Idle {
            self.opens = on;
            self.set(Timer::Point, now + if on { OPEN_MS } else { CLOSE_MS });
        }
    }

    fn left_pointer(&mut self, now: f64) {
        self.let_go(now);
        self.clear(&[Timer::Point]);
        self.held = false;
        self.view.open = false;
    }

    pub(super) fn flew_away(&mut self, now: f64) {
        self.left_pointer(now);
    }

    pub(super) fn toggle_all(&mut self, now: f64, host: &mut dyn Host) {
        self.view.all = !self.view.all;
        host.remember_all(self.view.all);
        self.change(now, host);
    }

    pub(super) fn capture_cleared(&mut self, now: f64, host: &mut dyn Host) {
        if self.view.state.is_cancelled() {
            self.dismiss_now(now, host);
        }
    }

    pub(super) fn dismiss(&mut self, now: f64, host: &mut dyn Host) {
        let cancelled = self.view.state.is_cancelled();
        self.dismiss_now(now, host);
        if cancelled {
            host.command(Command::DismissCancelled);
        }
    }

    pub(super) fn act(&mut self, host: &mut dyn Host) {
        match self.view.state {
            State::Error => {
                self.clear(&[Timer::Leave]);
                self.retry_began_at = self.updates;
                self.retrying = true;
                host.command(Command::Retry);
            }
            State::Cancelled | State::Interrupted => {
                self.clear(&[Timer::Leave]);
                host.command(Command::Resume);
            }
            State::PasteFailed => host.command(Command::Copy),
            _ => {}
        }
    }

    pub(super) fn finished(&mut self, now: f64, host: &mut dyn Host, command: &Command, worked: bool) {
        match command {
            Command::Retry if !worked && self.view.state == State::Error && self.updates == self.retry_began_at => self.dismiss_now(now, host),
            Command::Resume if !worked && self.view.state.is_cancelled() => self.dismiss_now(now, host),
            Command::Cancel if !worked => self.dismiss_now(now, host),
            Command::Copy if worked && self.view.state == State::PasteFailed => {
                self.view.copied = true;
                self.change(now, host);
                self.leave_after(now, COPIED_MS);
            }
            _ => {}
        }
    }

    pub(super) fn next_timer(&self) -> Option<f64> {
        self.timers.iter().flatten().copied().chain(self.audio.next_timer()).reduce(f64::min)
    }

    pub(super) fn fire(&mut self, now: f64, host: &mut dyn Host) {
        let Some(first) = self.next_timer() else { return };
        let Some(timer) = TIMERS.into_iter().find(|timer| self.timers[*timer as usize] == Some(first)) else {
            let status = self.audio.fire(now);
            self.audio_changed(now, host, status);
            return;
        };
        self.clear(&[timer]);
        match timer {
            Timer::Appear => self.show(now, host, State::Recording),
            Timer::Stage => {
                if let Some(stage) = self.next_stage {
                    self.show_stage(now, host, stage);
                }
            }
            Timer::Fail => self.fail(now, host),
            Timer::Leave if self.held && self.view.state != State::Unmuted => self.leave_after(now, 250.0),
            Timer::Leave => self.dismiss_now(now, host),
            Timer::Preview => {
                self.view.demo = false;
                self.show(now, host, State::Done);
                self.leave_after(now, 700.0);
            }
            Timer::Trouble => {
                self.view.trouble = true;
                self.change(now, host);
            }
            Timer::Point => {
                self.view.open = self.opens;
                self.change(now, host);
            }
        }
    }
}
