import { createTimers } from '../timers';
import { createPillSnapshotReceiver } from '../pillSnapshot';
import { createAudioStatus, type AudioStatus } from './audioStatus';
import { loadTimes, type ModelKind } from './loadTimes';
import { normalizePillEdge, type PillEdge } from './edge';
import { readSteps, type Step } from './steps';

export type PillState =
  | 'idle' | 'recording' | 'handsfree'
  | 'loading_model' | 'transcribing' | 'cleaning' | 'pasting'
  | 'done' | 'error' | 'cancelled' | 'interrupted'
  | 'paste_failed' | 'copied' | 'clipboard_warning'
  | 'muted' | 'unmuted';

export type PillView = {
  state: PillState;
  edge: PillEdge;
  context: string | null;
  app: boolean;
  cleanup: string | null;
  message: string;
  audio: AudioStatus;
  trouble: boolean;
  copied: boolean;
  demo: boolean;
  monitorScale: number | null;
  loading: ModelKind;
  loadMs: number;
  steps: Step[];
  listeningSince: number;
  workingSince: number;
  open: boolean;
  all: boolean;
};

export type PillCommand =
  | 'hide_dictation_pill' | 'stop_handless_mode' | 'stop_recording' | 'retry_transcription'
  | 'resume_cancelled_capture' | 'dismiss_cancelled_capture' | 'copy_paste_failure_to_clipboard' | 'move_pill'
  | 'overrule_mutes';

const STAGE_MIN_MS = 400;
export const TAP_DELAY_MS = 140;
export const DONE_MS = 1100;
const COPIED_MS = 1500;
const UNMUTED_MS = 800;
const NOTICE_MS = 5000;
const ACTIONABLE_MS = 10000;
const TROUBLE_MS = 2500;
const PREVIEW_VOICE_MS = 1300;
const OPEN_MS = 110;
const CLOSE_MS = 220;
const ALL_KEY = 'verenu:pill-all-steps';

const STAGES = ['transcribing', 'cleaning', 'pasting'] as const;
type Stage = (typeof STAGES)[number];

export const isListening = (state: PillState) => state === 'recording' || state === 'handsfree';
export const isWorking = (state: PillState) =>
  state === 'loading_model' || STAGES.includes(state as Stage);
const savedAll = {
  get() { try { return localStorage.getItem(ALL_KEY) === '1'; } catch { return false; } },
  set(all: boolean) { try { localStorage.setItem(ALL_KEY, all ? '1' : '0'); } catch {} },
};
const isAboutMuting = (state: PillState) => state === 'muted' || state === 'unmuted';
const isCancelled = (state: PillState) => state === 'cancelled' || state === 'interrupted';

export function createPillController({ change, invoke, listen, loads = loadTimes }: {
  change: (view: Readonly<PillView>) => void;
  listen?: () => void;
  invoke: (command: PillCommand, args?: Record<string, unknown>) => Promise<unknown>;
  loads?: typeof loadTimes;
}) {
  const timers = createTimers<'appear' | 'stage' | 'fail' | 'leave' | 'preview' | 'trouble' | 'point'>();
  const view: PillView = {
    state: 'idle', edge: 'bottom', context: null, app: false, cleanup: null, message: '',
    audio: 'starting', trouble: false, copied: false, demo: false, monitorScale: null,
    loading: 'speech', loadMs: 0, steps: [], listeningSince: 0, workingSince: 0, open: false, all: savedAll.get(),
  };
  let backendState = 'idle';
  let updates = 0;
  let stageShownAt = 0;
  let nextStage: Stage | null = null;
  let backendStage: Stage = 'transcribing';
  let loadingSince = 0;
  let carriedMs = 0;
  let held = false;
  let retrying = false;
  let leaveMs = 0;

  const audio = createAudioStatus((status) => {
    view.audio = status;
    timers.clear('trouble');
    view.trouble = false;
    if (status === 'weak' || status === 'unheard') {
      timers.set('trouble', () => { view.trouble = true; change(view); }, TROUBLE_MS);
    }
    if (isListening(view.state)) change(view);
  });

  function show(state: PillState) {
    view.state = state;
    view.copied = false;
    change(view);
  }

  function leaveAfter(ms: number) {
    leaveMs = ms;
    timers.set('leave', () => {
      if (held && view.state !== 'unmuted') leaveAfter(250);
      else dismiss();
    }, ms);
  }

  function dismiss() {
    const expectedState = backendState;
    backendState = 'idle';
    leave();
    void invoke('hide_dictation_pill', { expectedState }).catch(() => {});
  }

  function leave() {
    timers.clearAll();
    audio.stop();
    nextStage = null;
    view.context = null;
    view.app = false;
    view.cleanup = null;
    view.demo = false;
    view.steps = [];
    view.open = false;
    held = false;
    retrying = false;
    if (view.state !== 'idle') show('idle');
  }

  function showStage(stage: Stage) {
    nextStage = null;
    stageShownAt = performance.now();
    show(stage);
  }

  function onStage(stage: string | null) {
    if (!STAGES.includes(stage as Stage) || !isWorking(view.state) || view.state === stage) return;
    const wait = STAGE_MIN_MS - (performance.now() - stageShownAt);
    if (view.state === 'loading_model' || wait <= 0) {
      timers.clear('stage');
      showStage(stage as Stage);
      return;
    }
    nextStage = stage as Stage;
    if (!timers.has('stage')) timers.set('stage', () => { if (nextStage) showStage(nextStage); }, wait);
  }

  function onState(incoming: string) {
    const wasWorking = isWorking(view.state);
    const listened = isListening(backendState as PillState);
    backendState = incoming;
    updates += 1;
    if (!isListening(incoming as PillState)) {
      audio.stop();
    }
    else if (!listened) {
      view.audio = 'starting';
      view.listeningSince = performance.now() - carriedMs;
      audio.start();
      listen?.();
    }
    timers.clear('appear', 'leave', 'preview', 'fail');
    if (incoming !== 'processing') {
      if (incoming !== 'error' && incoming !== 'loading_local_model') retrying = false;
      timers.clear('stage');
      nextStage = null;
    }
    view.demo = incoming === 'preview';
    switch (incoming) {
      case 'recording':
        if (view.state === 'idle' || isAboutMuting(view.state)) timers.set('appear', () => show('recording'), TAP_DELAY_MS);
        else show('recording');
        return;
      case 'processing':
        if (!wasWorking) view.workingSince = performance.now();
        if (view.state === 'loading_model') {
          loads.remember(view.loading, performance.now() - loadingSince);
          showStage(backendStage);
        } else if (!wasWorking) showStage('transcribing');
        return;
      case 'loading_local_model':
        view.loading = backendStage === 'cleaning' ? 'cleanup' : 'speech';
        view.loadMs = loads.expected(view.loading);
        loadingSince = performance.now();
        show('loading_model');
        return;
      case 'preview':
        view.audio = 'healthy';
        view.context = null;
        show('recording');
        timers.set('preview', () => {
          view.demo = false;
          show('done');
          leaveAfter(700);
        }, PREVIEW_VOICE_MS);
        return;
      case 'done':
        show('done');
        leaveAfter(DONE_MS);
        return;
      case 'error': {
        const wait = retrying && wasWorking ? STAGE_MIN_MS - (performance.now() - stageShownAt) : 0;
        retrying = false;
        const fail = () => { show('error'); leaveAfter(ACTIONABLE_MS); };
        if (wait > 0) timers.set('fail', fail, wait);
        else fail();
        return;
      }
      case 'cancelled': case 'interrupted': case 'paste_failed':
        show(incoming);
        leaveAfter(ACTIONABLE_MS);
        return;
      case 'copied': case 'clipboard_warning':
        show(incoming);
        leaveAfter(NOTICE_MS);
        return;
      case 'handsfree': case 'muted':
        show(incoming);
        return;
      case 'unmuted':
        timers.clear('point');
        view.open = false;
        show('unmuted');
        leaveAfter(UNMUTED_MS);
        return;
      default:
        leave();
    }
  }

  const receive = createPillSnapshotReceiver({
    placement: ({ edge: chosen, monitor_scale: scale, stage, carried_ms: carried }) => {
      backendStage = STAGES.includes(stage as Stage) ? stage as Stage : 'transcribing';
      carriedMs = typeof carried === 'number' && carried > 0 ? carried : 0;
      const edge = normalizePillEdge(chosen);
      if (edge !== view.edge && view.state === 'idle' && backendState !== 'idle') {
        void invoke('move_pill', { animate: false }).catch(() => {});
      }
      view.edge = edge;
      view.monitorScale = typeof scale === 'number' && scale >= 0.5 && scale <= 8 ? scale : null;
    },
    message: (message) => { view.message = message ?? ''; },
    state: onState,
    context: (context, state, isApp) => {
      if (state === 'idle') return;
      view.context = context?.trim() || null;
      view.app = isApp;
    },
    stage: onStage,
    details: ({ state, cleanup, steps }) => {
      if (state === 'idle') return;
      view.steps = readSteps(steps, performance.now());
      view.cleanup = cleanup ?? null;
      change(view);
    },
  });

  const letGo = () => {
    if (held && view.state !== 'unmuted' && timers.has('leave')) leaveAfter(Math.min(leaveMs, view.state === 'done' ? 900 : NOTICE_MS));
  };

  return {
    view: view as Readonly<PillView>,
    receive,
    get backendState() { return backendState; },
    audioLevel: (level: number) => audio.level(level),
    speechDetected: () => audio.speech(),
    point(on: boolean) {
      if (!on) letGo();
      held = on;
      if (view.open === on) return timers.clear('point');
      if (view.state === 'idle') return;
      timers.set('point', () => { view.open = on; change(view); }, on ? OPEN_MS : CLOSE_MS);
    },
    leftPointer() {
      letGo();
      timers.clear('point');
      held = false;
      view.open = false;
    },
    toggleAll() {
      view.all = !view.all;
      savedAll.set(view.all);
      change(view);
    },
    unmute: () => invoke('overrule_mutes').catch(() => {}),
    captureCleared() { if (isCancelled(view.state)) dismiss(); },
    confirm: () => invoke('stop_handless_mode').catch(() => {}),
    cancel: () => invoke('stop_recording').catch(() => dismiss()),
    dismiss() {
      const cancelled = isCancelled(view.state);
      dismiss();
      if (cancelled) void invoke('dismiss_cancelled_capture').catch(() => {});
    },
    async act() {
      switch (view.state) {
        case 'error': {
          timers.clear('leave');
          const before = updates;
          retrying = true;
          await invoke('retry_transcription', { newestOnly: true })
            .catch(() => { if (view.state === 'error' && updates === before) dismiss(); });
          return;
        }
        case 'cancelled': case 'interrupted':
          timers.clear('leave');
          await invoke('resume_cancelled_capture').catch(() => {
            if (isCancelled(view.state)) dismiss();
          });
          return;
        case 'paste_failed':
          await invoke('copy_paste_failure_to_clipboard').then(() => {
            if (view.state !== 'paste_failed') return;
            view.copied = true;
            change(view);
            leaveAfter(COPIED_MS);
          }).catch(() => {});
          return;
      }
    },
    destroy() {
      timers.clearAll();
      audio.stop();
    },
  };
}
