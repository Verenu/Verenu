import { SvelteSet } from 'svelte/reactivity';
import { invoke, listen } from '../tauri';
import { isAndroid, isMac } from '../platform';
import { classifyIpcError, formatIpcError, type ErrorKind } from '../errors';
import { hotkeyWatchCodes, matchesHotkey } from '../hotkey.svelte';

const TAP_MS = 700;
const TAP_HINT_DELAY_MS = 500;
const SILENCE = 0.03;

export type TryPhase = 'idle' | 'listening' | 'working' | 'done' | 'failed';

export const setupTest = { active: false };

const SLOW_MS = 12_000;

export class TryRecorder {
  phase = $state<TryPhase>('idle');
  text = $state('');
  error = $state<{ kind: ErrorKind; message: string } | null>(null);
  level = $state(0);
  slow = $state(false);
  readonly held = new SvelteSet<string>();
  tooQuick = $state(false);
  practicing = $state(false);
  practiced = $state(0);
  silent = $state(false);

  private recordingId = 0;
  private away = true;
  private visits = 0;
  private stale = false;
  private startedAt = 0;
  private peak = 0;
  private levels = 0;
  private recording = false;
  private starting = false;
  private stopWhenStarted = false;
  private destroyed = false;
  private slowTimer: ReturnType<typeof setTimeout> | undefined;
  private tapTimer: ReturnType<typeof setTimeout> | undefined;
  private excused = false;
  private stops: Array<() => void> = [];

  constructor(private ready: () => boolean, private onText: (text: string) => void, private practice: () => boolean = () => false) {
    $effect(() => {
      const keydown = (event: KeyboardEvent) => this.keydown(event);
      const keyup = (event: KeyboardEvent) => this.keyup(event);
      const blur = () => { this.held.clear(); this.excused ||= this.recording || this.starting; void this.stop(); };
      window.addEventListener('keydown', keydown, { capture: true });
      window.addEventListener('keyup', keyup, { capture: true });
      window.addEventListener('blur', blur);
      this.on<string>('verenu:transcribed', (text) => this.transcribed(text));
      this.on<string>('verenu:error', (message) => { if (!this.ignores(true) && this.phase !== 'idle') this.fail(message); });
      this.on('verenu:setup-try-ended', () => { if (!this.ignores(true)) this.ended(); });
      this.on('verenu:tap-hint', () => { if (this.phase === 'idle') this.tooQuick = true; });
      this.on<string>('pill-state', (state) => this.pillState(state));
      this.on<{ state?: string }>('pill-snapshot', (snapshot) => this.pillState(snapshot?.state ?? ''));
      this.on<number>('audio-level', (level) => this.heard(level));
      return () => {
        this.destroyed = true;
        setupTest.active = false;
        clearTimeout(this.slowTimer);
        clearTimeout(this.tapTimer);
        if (!this.away) this.discard();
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

  private heard(level: number) {
    this.level = this.phase === 'listening' ? Math.min(1, Math.max(0, level ?? 0)) : 0;
    this.levels++;
    this.peak = Math.max(this.peak, this.level);
  }

  private setPhase(phase: TryPhase) {
    this.phase = phase;
    setupTest.active = phase !== 'idle' && phase !== 'done';
    this.slow = false;
    clearTimeout(this.slowTimer);
    if (phase !== 'listening') this.level = 0;
    if (phase === 'working') this.slowTimer = setTimeout(() => { this.slow = true; }, SLOW_MS);
  }

  visit(present: boolean) {
    if (present === !this.away) return;
    this.away = !present;
    if (present) return;
    this.visits++;
    this.stale ||= this.phase === 'working';
    this.discard();
    this.reset();
  }

  private discard() {
    if (!this.starting) this.throwAway(this.recording ? this.recordingId : null);
    this.recording = false;
    this.practicing = false;
  }

  private throwAway(recording: number | null) {
    void invoke('discard_setup_try_recording', { recording }).catch(() => {});
  }

  private ignores(ended: boolean): boolean {
    const ignored = this.away || this.stale;
    if (ended) this.stale = false;
    return ignored;
  }

  private pillState(state: string) {
    if (this.ignores(state === 'idle')) return;
    if (state === 'recording' || state === 'handsfree') {
      if (this.phase !== 'listening') { this.error = null; this.forgetTap(); this.setPhase('listening'); }
    } else if ((state === 'processing' || state === 'loading_local_model') && this.phase !== 'working') {
      this.setPhase('working');
    } else if ((state === 'idle' || state === '') && this.phase === 'listening' && !this.recording && !this.starting) {
      this.tapped();
      this.setPhase('idle');
    } else if (state === 'idle') {
      this.ended();
    }
  }

  private ended() {
    if (this.phase === 'working') this.fail('Nothing was transcribed');
  }

  private tapped() {
    clearTimeout(this.tapTimer);
    this.tapTimer = undefined;
    if (this.excused) return;
    this.tapTimer = setTimeout(() => {
      this.tapTimer = undefined;
      if (this.phase === 'idle') this.tooQuick = true;
    }, TAP_HINT_DELAY_MS);
  }

  private forgetTap() {
    this.tooQuick = false;
    this.excused = this.tapTimer !== undefined;
    clearTimeout(this.tapTimer);
    this.tapTimer = undefined;
  }

  private transcribed(text: string) {
    if (this.ignores(true)) return;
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
    this.practicing = false;
    if (!isAndroid && classifyIpcError(error).kind === 'too-short') {
      this.tapped();
      this.setPhase('idle');
      return;
    }
    this.error = { kind: classifyIpcError(error).kind, message: formatIpcError(error, 'Could not complete this recording') };
    this.setPhase('failed');
  }

  private listens() {
    return !isMac && !isAndroid && (this.ready() || this.practice());
  }

  private keydown(event: KeyboardEvent) {
    if (!this.listens() || !hotkeyWatchCodes().has(event.code)) return;
    this.held.add(event.code);
    if (!matchesHotkey(this.held)) return;
    event.preventDefault();
    event.stopPropagation();
    if (!event.repeat) void this.start();
  }

  private keyup(event: KeyboardEvent) {
    if (!this.held.has(event.code)) return;
    const chord = matchesHotkey(this.held);
    this.held.delete(event.code);
    if (!chord) return;
    event.preventDefault();
    event.stopPropagation();
    void this.stop();
  }

  async start() {
    const practicing = !this.ready();
    if ((practicing && !this.practice()) || this.recording || this.starting || this.destroyed || this.away) return;
    this.practicing = practicing;
    this.forgetTap();
    this.silent = false;
    this.startedAt = performance.now();
    this.peak = 0;
    this.levels = 0;
    this.starting = true;
    this.stopWhenStarted = false;
    this.error = null;
    this.setPhase('listening');
    const visit = this.visits;
    const left = () => this.destroyed || visit !== this.visits;
    try {
      this.recordingId = await invoke<number>('start_setup_try_recording');
      this.recording = true;
      this.stale = false;
      if (left()) { this.throwAway(this.recordingId); this.recording = false; this.practicing = false; }
    } catch (err) {
      const native = classifyIpcError(err).kind === 'already-recording';
      if (left()) { if (native) this.throwAway(null); } else if (!native) this.fail(err);
    } finally {
      this.starting = false;
    }
    if (this.recording && this.stopWhenStarted) void this.stop();
  }

  async stop() {
    if (this.starting) { this.stopWhenStarted = true; return; }
    if (!this.recording) return;
    this.recording = false;
    const quick = performance.now() - this.startedAt < TAP_MS;
    if (this.practicing && (quick || !this.ready())) {
      if (quick) this.tapped();
      this.silent = !quick && this.levels > 5 && this.peak < SILENCE;
      if (!quick && !this.silent) this.practiced++;
      this.practicing = false;
      this.setPhase('idle');
      await invoke('discard_setup_try_recording', { recording: this.recordingId }).catch(() => {});
      return;
    }
    this.practicing = false;
    if (quick) {
      this.tapped();
      this.setPhase('idle');
      await invoke('discard_setup_try_recording', { recording: this.recordingId }).catch(() => {});
      return;
    }
    this.setPhase('working');
    try {
      await invoke('stop_setup_try_recording', { recording: this.recordingId });
    } catch (err) {
      if (!this.away) this.fail(err);
    }
  }

  toggle() {
    void (this.phase === 'listening' ? this.stop() : this.start());
  }

  reset() {
    this.held.clear();
    this.error = null;
    this.text = '';
    this.forgetTap();
    this.setPhase('idle');
  }
}
