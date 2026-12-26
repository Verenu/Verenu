import { invoke, listen } from '../tauri';
import { isAndroid, isMac } from '../platform';
import { classifyIpcError, formatIpcError, type ErrorKind } from '../errors';
import { hotkeyWatchCodes, matchesHotkey } from '../hotkey.svelte';

export type TryPhase = 'idle' | 'listening' | 'working' | 'done' | 'failed';

/** How long to wait for text after the keys are released before saying it is taking long. */
const SLOW_MS = 12_000;

/**
 * Runs the test dictation: the same recording and transcription as everywhere else,
 * reported as events instead of typed into another app.
 *
 * On macOS the native hook sees the shortcut even while Verenu is focused, so only the
 * other platforms watch keys here.
 */
export class TryRecorder {
  phase = $state<TryPhase>('idle');
  text = $state('');
  error = $state<{ kind: ErrorKind; message: string } | null>(null);
  /** Microphone level while listening, 0 to 1. */
  level = $state(0);
  slow = $state(false);

  private pressed = new Set<string>();
  private recording = false;
  private starting = false;
  private stopWhenStarted = false;
  private destroyed = false;
  private slowTimer: ReturnType<typeof setTimeout> | undefined;
  private stops: Array<() => void> = [];

  /** `ready` says whether a recording made now can become text. */
  constructor(private ready: () => boolean, private onText: (text: string) => void) {
    $effect(() => {
      const keydown = (event: KeyboardEvent) => this.keydown(event);
      const keyup = (event: KeyboardEvent) => this.keyup(event);
      const blur = () => { this.pressed.clear(); void this.stop(); };
      window.addEventListener('keydown', keydown, { capture: true });
      window.addEventListener('keyup', keyup, { capture: true });
      window.addEventListener('blur', blur);
      this.on<string>('verenu:transcribed', (text) => this.transcribed(text));
      this.on<string>('verenu:error', (message) => { if (this.phase !== 'idle') this.fail(message); });
      // The pill reports the same states when the shortcut was caught outside this window.
      this.on<string>('pill-state', (state) => this.pillState(state));
      this.on<{ state?: string }>('pill-snapshot', (snapshot) => this.pillState(snapshot?.state ?? ''));
      this.on<number>('audio-level', (level) => { this.level = this.phase === 'listening' ? Math.min(1, Math.max(0, level ?? 0)) : 0; });
      return () => {
        this.destroyed = true;
        clearTimeout(this.slowTimer);
        if (this.recording || this.starting) void invoke('stop_setup_try_recording').catch(() => {});
        for (const stop of this.stops) stop();
        window.removeEventListener('keydown', keydown, { capture: true });
        window.removeEventListener('keyup', keyup, { capture: true });
        window.removeEventListener('blur', blur);
      };
    });
  }

  private on<T>(event: string, handle: (payload: T) => void) {
    void listen<T>(event, (message) => { if (!this.destroyed) handle(message.payload); })
      .then((stop) => { if (this.destroyed) stop(); else this.stops.push(stop); })
      .catch(() => {});
  }

  private setPhase(phase: TryPhase) {
    this.phase = phase;
    this.slow = false;
    clearTimeout(this.slowTimer);
    if (phase !== 'listening') this.level = 0;
    if (phase === 'working') this.slowTimer = setTimeout(() => { this.slow = true; }, SLOW_MS);
  }

  private pillState(state: string) {
    if (state === 'recording' || state === 'handsfree') {
      if (this.phase !== 'listening') { this.error = null; this.setPhase('listening'); }
    } else if ((state === 'processing' || state === 'loading_local_model') && this.phase !== 'working') {
      this.setPhase('working');
    } else if ((state === 'idle' || state === '') && this.phase === 'listening' && !this.recording && !this.starting) {
      // A tap too short to hold any speech ends without text or an error.
      this.setPhase('idle');
    }
  }

  private transcribed(text: string) {
    this.error = null;
    if (!text?.trim()) {
      this.fail('Nothing was transcribed');
      return;
    }
    this.text = text.trim();
    this.setPhase('done');
    this.onText(this.text);
  }

  private fail(error: unknown) {
    this.recording = false;
    this.error = { kind: classifyIpcError(error).kind, message: formatIpcError(error, 'Could not complete this recording') };
    this.setPhase('failed');
  }

  /** True when the keys should start a test: the engine works and nobody is typing in a field that needs them. */
  private listens() {
    return !isMac && !isAndroid && this.ready();
  }

  private keydown(event: KeyboardEvent) {
    if (!this.listens() || !hotkeyWatchCodes().has(event.code)) return;
    this.pressed.add(event.code);
    if (!matchesHotkey(this.pressed)) return;
    event.preventDefault();
    event.stopPropagation();
    if (!event.repeat) void this.start();
  }

  private keyup(event: KeyboardEvent) {
    if (!this.pressed.has(event.code)) return;
    const chord = matchesHotkey(this.pressed);
    this.pressed.delete(event.code);
    if (!chord) return;
    event.preventDefault();
    event.stopPropagation();
    void this.stop();
  }

  async start() {
    if (!this.ready() || this.recording || this.starting || this.destroyed) return;
    this.starting = true;
    this.stopWhenStarted = false;
    this.error = null;
    this.setPhase('listening');
    try {
      await invoke('start_setup_try_recording');
      if (this.destroyed) {
        void invoke('stop_setup_try_recording').catch(() => {});
        return;
      }
      this.recording = true;
    } catch (err) {
      // The native shortcut got there first and is already recording.
      if (!this.destroyed && classifyIpcError(err).kind !== 'already-recording') this.fail(err);
    } finally {
      this.starting = false;
    }
    if (this.recording && this.stopWhenStarted) void this.stop();
  }

  async stop() {
    // Keys released while the microphone was still opening.
    if (this.starting) { this.stopWhenStarted = true; return; }
    if (!this.recording) return;
    this.recording = false;
    this.setPhase('working');
    try {
      await invoke('stop_setup_try_recording');
    } catch (err) {
      this.fail(err);
    }
  }

  /** For the on-screen button, which works without the shortcut. */
  toggle() {
    void (this.phase === 'listening' ? this.stop() : this.start());
  }

  reset() {
    this.pressed.clear();
    this.error = null;
    this.text = '';
    this.setPhase('idle');
  }
}
