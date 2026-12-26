/**
 * Turns what the backend publishes into what the pill shows: which state, for
 * how long, and what its buttons do. Knows nothing about drawing.
 */
import { createTimers } from '../timers';
import { createPillSnapshotReceiver } from '../pillSnapshot';
import { createAudioStatus, type AudioStatus } from './audioStatus';
import { loadTimes, type ModelKind } from './loadTimes';
import { normalizePillEdge, type PillEdge } from './edge';

export type PillState =
  | 'idle' | 'recording' | 'handsfree'
  | 'loading_model' | 'transcribing' | 'cleaning' | 'pasting'
  | 'done' | 'undone' | 'error' | 'cancelled' | 'interrupted'
  | 'paste_failed' | 'copied' | 'clipboard_warning';

export type PillView = {
  state: PillState;
  edge: PillEdge;
  context: string | null;
  cleanup: string | null;
  message: string;
  audio: AudioStatus;
  /** The microphone has been hard to hear for long enough to say so. */
  trouble: boolean;
  canUndo: boolean;
  /** Paste failure text is on the clipboard now. */
  copied: boolean;
  /** Draws a made-up voice, for the preview in Settings. */
  demo: boolean;
  monitorScale: number | null;
  /** The local model being waited for, and how long that took last time. */
  loading: ModelKind;
  loadMs: number;
};

export type PillCommand =
  | 'hide_dictation_pill' | 'stop_handless_mode' | 'stop_recording' | 'retry_transcription'
  | 'resume_cancelled_capture' | 'dismiss_cancelled_capture' | 'copy_paste_failure_to_clipboard'
  | 'undo_last_paste';

const STAGE_MIN_MS = 400;
/** A shortcut that begins like the dictation key should not flash the pill. */
export const TAP_DELAY_MS = 140;
export const DONE_MS = 1100;
export const DONE_UNDO_MS = 1800;
const UNDONE_MS = 1200;
const COPIED_MS = 1500;
const NOTICE_MS = 5000;
const ACTIONABLE_MS = 10000;
/** People pause before they speak, so silence is not a problem right away. */
const TROUBLE_MS = 2500;
const PREVIEW_VOICE_MS = 1300;

const STAGES = ['transcribing', 'cleaning', 'pasting'] as const;
type Stage = (typeof STAGES)[number];

export const isListening = (state: PillState) => state === 'recording' || state === 'handsfree';
export const isWorking = (state: PillState) =>
  state === 'loading_model' || STAGES.includes(state as Stage);
const isCancelled = (state: PillState) => state === 'cancelled' || state === 'interrupted';

export function createPillController({ change, invoke, loads = loadTimes }: {
  change: (view: Readonly<PillView>) => void;
  invoke: (command: PillCommand, args?: Record<string, unknown>) => Promise<unknown>;
  loads?: typeof loadTimes;
}) {
  const timers = createTimers<'appear' | 'stage' | 'leave' | 'preview' | 'trouble'>();
  const view: PillView = {
    state: 'idle', edge: 'bottom', context: null, cleanup: null, message: '',
    audio: 'starting', trouble: false, canUndo: false, copied: false, demo: false, monitorScale: null,
    loading: 'speech', loadMs: 0,
  };
  /** The state the backend is in, which is what it checks replies against. */
  let backendState = 'idle';
  let stageShownAt = 0;
  let nextStage: Stage | null = null;
  /** What the backend is working on, which a model load only interrupts. */
  let backendStage: Stage = 'transcribing';
  let loadingSince = 0;
  let held = false;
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
    if (state !== 'done') view.canUndo = false;
    change(view);
  }

  function leaveAfter(ms: number) {
    leaveMs = ms;
    timers.set('leave', () => {
      if (held) leaveAfter(250);
      else dismiss();
    }, ms);
  }

  /** The backend goes idle at once and unmaps the window after the exit. */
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
    view.cleanup = null;
    view.demo = false;
    if (view.state !== 'idle') show('idle');
  }

  function showStage(stage: Stage) {
    nextStage = null;
    stageShownAt = performance.now();
    show(stage);
  }

  /** Each stage stays readable for a moment, and only the newest one waits. */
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
    // Starts with the microphone, not with the pill, so nothing heard before it
    // appears is missed.
    const listened = isListening(backendState as PillState);
    backendState = incoming;
    if (!isListening(incoming as PillState)) audio.stop();
    else if (!listened) {
      // The preview in Settings only pretends to hear a voice.
      view.audio = 'starting';
      audio.start();
    }
    timers.clear('appear', 'leave', 'preview');
    if (incoming !== 'processing') {
      timers.clear('stage');
      nextStage = null;
    }
    view.demo = incoming === 'preview';
    switch (incoming) {
      case 'recording':
        if (view.state === 'idle') timers.set('appear', () => show('recording'), TAP_DELAY_MS);
        else show('recording');
        return;
      case 'processing':
        // A stage follows in its own update; until then this is the first one.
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
      case 'error': case 'cancelled': case 'interrupted': case 'paste_failed':
        show(incoming);
        leaveAfter(ACTIONABLE_MS);
        return;
      case 'copied': case 'clipboard_warning':
        show(incoming);
        leaveAfter(NOTICE_MS);
        return;
      case 'handsfree':
        show('handsfree');
        return;
      default:
        leave();
    }
  }

  const receive = createPillSnapshotReceiver({
    placement: ({ edge, monitor_scale: scale, stage }) => {
      backendStage = STAGES.includes(stage as Stage) ? stage as Stage : 'transcribing';
      view.edge = normalizePillEdge(edge);
      view.monitorScale = typeof scale === 'number' && scale >= 0.5 && scale <= 8 ? scale : null;
    },
    message: (message) => { view.message = message ?? ''; },
    state: onState,
    // Leaving clears these once; an idle update must not blank them mid-exit.
    context: (context, state) => { if (state !== 'idle') view.context = context?.trim() || null; },
    stage: onStage,
    details: ({ state, cleanup, can_undo: canUndo }) => {
      if (state === 'idle') return;
      view.cleanup = cleanup ?? null;
      if (view.state === 'done' && canUndo && !view.canUndo) {
        view.canUndo = true;
        leaveAfter(DONE_UNDO_MS);
      }
      change(view);
    },
  });

  return {
    view: view as Readonly<PillView>,
    receive,
    get backendState() { return backendState; },
    audioLevel: (level: number) => audio.level(level),
    speechDetected: () => audio.speech(),
    /** Someone is pointing at the pill or has focused it, so it waits for them. */
    hold(value: boolean) {
      if (held && !value && timers.has('leave')) leaveAfter(Math.min(leaveMs, 900));
      held = value;
    },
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
        case 'error':
          timers.clear('leave');
          await invoke('retry_transcription').catch(() => { if (view.state === 'error') dismiss(); });
          return;
        case 'cancelled': case 'interrupted':
          timers.clear('leave');
          await invoke('resume_cancelled_capture').catch(() => { if (isCancelled(view.state)) dismiss(); });
          return;
        case 'paste_failed':
          await invoke('copy_paste_failure_to_clipboard').then(() => {
            if (view.state !== 'paste_failed') return;
            view.copied = true;
            change(view);
            leaveAfter(COPIED_MS);
          }).catch(() => {});
          return;
        case 'done':
          if (!view.canUndo) return;
          timers.clear('leave');
          await invoke('undo_last_paste').then(() => {
            if (view.state !== 'done') return;
            show('undone');
            leaveAfter(UNDONE_MS);
          }).catch(() => { if (view.state === 'done') dismiss(); });
          return;
      }
    },
    destroy() {
      timers.clearAll();
      audio.stop();
    },
  };
}
