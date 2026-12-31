import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { createPillController, DONE_MS, TAP_DELAY_MS } from './controller';

beforeEach(() => { vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'performance'] }); });
afterEach(() => { vi.useRealTimers(); });

const loads = { expected: vi.fn(() => 3000), remember: vi.fn() };

function setup() {
  loads.expected.mockClear();
  loads.remember.mockClear();
  const states: string[] = [];
  const invoke = vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(async () => undefined);
  const pill = createPillController({
    change: (view) => { if ((states[states.length - 1] ?? 'idle') !== view.state) states.push(view.state); },
    invoke,
    loads,
  });
  let revision = 0;
  const snapshot = { state: 'idle', context: null as string | null, context_is_app: false, message: null as string | null, stage: null as string | null,
    cleanup: null as string | null, edge: 'left', monitor_scale: 1.25, carried_ms: 0,
    state_revision: 0, context_revision: 0, message_revision: 0, stage_revision: 0 };
  const send = (update: Partial<typeof snapshot>) => {
    revision++;
    Object.assign(snapshot, update);
    if (update.state !== undefined) {
      snapshot.state_revision = snapshot.message_revision = revision;
      if (update.message === undefined) snapshot.message = null;
    } else if (update.message !== undefined) {
      snapshot.message_revision = revision;
    }
    if (update.stage !== undefined) snapshot.stage_revision = revision;
    if (update.context !== undefined) snapshot.context_revision = revision;
    pill.receive({ ...snapshot, revision });
  };
  return { pill, states, invoke, send };
}

it('does not flash for a shortcut that only starts like the dictation key', () => {
  const { states, send } = setup();
  send({ state: 'recording' });
  vi.advanceTimersByTime(TAP_DELAY_MS - 1);
  send({ state: 'idle' });
  vi.advanceTimersByTime(1000);
  expect(states).toEqual([]);
});

it('goes from a whole dictation to done and leaves by itself', () => {
  const { pill, states, invoke, send } = setup();
  send({ state: 'recording', context: 'Slack' });
  vi.advanceTimersByTime(TAP_DELAY_MS);
  expect(pill.view).toMatchObject({ state: 'recording', context: 'Slack', edge: 'left', monitorScale: 1.25 });
  send({ state: 'processing' });
  send({ stage: 'transcribing' });
  vi.advanceTimersByTime(600);
  send({ stage: 'cleaning' });
  vi.advanceTimersByTime(600);
  send({ state: 'done' });
  vi.advanceTimersByTime(DONE_MS);
  expect(states).toEqual(['recording', 'transcribing', 'cleaning', 'done', 'idle']);
  expect(invoke).toHaveBeenCalledWith('hide_dictation_pill', { expectedState: 'done' });
});

it('knows an app that is recording from a context, until the next dictation', () => {
  const { pill, send } = setup();
  send({ state: 'handsfree' });
  send({ context: 'App: Notes', context_is_app: true });
  expect(pill.view).toMatchObject({ context: 'App: Notes', app: true });
  send({ state: 'recording', context: 'Slack', context_is_app: false });
  expect(pill.view).toMatchObject({ context: 'Slack', app: false });
  send({ state: 'handsfree', context: 'App: Notes', context_is_app: true });
  send({ state: 'idle' });
  expect(pill.view).toMatchObject({ context: null, app: false });
});

it('keeps each stage readable and skips to the newest', () => {
  const { states, send } = setup();
  send({ state: 'processing' });
  vi.advanceTimersByTime(100);
  send({ stage: 'cleaning' });
  vi.advanceTimersByTime(100);
  send({ stage: 'pasting' });
  expect(states).toEqual(['transcribing']);
  vi.advanceTimersByTime(200);
  expect(states).toEqual(['transcribing', 'pasting']);
});

it('forgets a failed retry when something newer starts', async () => {
  const { pill, invoke, send } = setup();
  send({ state: 'error', message: 'No connection' });
  invoke.mockImplementationOnce(async () => {
    send({ state: 'processing' });
    send({ state: 'error', message: 'No connection' });
  });
  await pill.act();
  send({ state: 'handsfree' });
  vi.advanceTimersByTime(1000);
  expect(pill.view.state).toBe('handsfree');
  // Without a retry, a failure shows right away.
  send({ state: 'processing' });
  send({ state: 'error', message: 'No connection' });
  expect(pill.view.state).toBe('error');
});

it('drops a waiting stage when the dictation ends', () => {
  const { states, send } = setup();
  send({ state: 'processing' });
  send({ stage: 'cleaning' });
  send({ state: 'error', message: 'No connection' });
  vi.advanceTimersByTime(1000);
  expect(states).toEqual(['transcribing', 'error']);
});

it('has nothing to do when done', async () => {
  const { pill, invoke, send } = setup();
  send({ state: 'done' });
  await pill.act();
  expect(invoke).not.toHaveBeenCalled();
});

it('hears a microphone that is live before the pill appears', () => {
  const { pill, send } = setup();
  send({ state: 'recording' });
  pill.speechDetected();
  vi.advanceTimersByTime(TAP_DELAY_MS);
  expect(pill.view).toMatchObject({ state: 'recording', audio: 'healthy' });
});

it('runs each action once and falls back to leaving when it fails', async () => {
  const { pill, invoke, send } = setup();
  send({ state: 'error', message: 'Nope' });
  expect(pill.view.message).toBe('Nope');
  await pill.act();
  expect(invoke).toHaveBeenLastCalledWith('retry_transcription', { newestOnly: true });
  send({ state: 'cancelled' });
  invoke.mockRejectedValueOnce(new Error('gone'));
  await pill.act();
  expect(pill.view.state).toBe('idle');
  send({ state: 'interrupted' });
  pill.dismiss();
  expect(invoke).toHaveBeenCalledWith('hide_dictation_pill', { expectedState: 'interrupted' });
  expect(invoke).toHaveBeenLastCalledWith('dismiss_cancelled_capture');
});

it('keeps the reason a retry failed', async () => {
  const { pill, invoke, send } = setup();
  send({ state: 'error', message: 'No speech detected' });
  invoke.mockImplementationOnce(async () => {
    send({ state: 'processing' });
    send({ state: 'error', message: 'Nothing transcribed' });
    throw new Error('Nothing transcribed');
  });
  await pill.act();
  // The attempt stays readable for a moment, so the button never seems to do nothing.
  expect(pill.view.state).toBe('transcribing');
  vi.advanceTimersByTime(400);
  expect(pill.view).toMatchObject({ state: 'error', message: 'Nothing transcribed' });
  invoke.mockRejectedValueOnce(new Error('Already recording'));
  await pill.act();
  expect(pill.view.state).toBe('idle');
});

it('says why Undo could not start the microphone again', async () => {
  const { pill, invoke, send } = setup();
  send({ state: 'cancelled' });
  invoke.mockImplementation(async (command) => {
    if (command !== 'resume_cancelled_capture') return undefined;
    send({ state: 'clipboard_warning', message: 'Failed to start recording: No microphone was found.' });
    throw new Error('no microphone');
  });
  await pill.act();
  expect(pill.view).toMatchObject({ state: 'clipboard_warning', message: expect.stringMatching(/no microphone/i) });
  expect(invoke).not.toHaveBeenCalledWith('hide_dictation_pill', expect.anything());
});

it('confirms a copy and then leaves', async () => {
  const { pill, send } = setup();
  send({ state: 'paste_failed', message: 'Partly pasted' });
  await pill.act();
  expect(pill.view.copied).toBe(true);
  vi.advanceTimersByTime(1500);
  expect(pill.view.state).toBe('idle');
});

it('leaves actionable and informational states after their time', () => {
  const { pill, send } = setup();
  for (const [state, ms] of [['error', 10000], ['copied', 5000]] as const) {
    send({ state });
    vi.advanceTimersByTime(ms - 1);
    expect(pill.view.state).toBe(state);
    vi.advanceTimersByTime(1);
    expect(pill.view.state).toBe('idle');
  }
});

it('previews a chosen edge with a short made-up dictation', () => {
  const { pill, states, send } = setup();
  send({ state: 'preview' });
  expect(pill.view).toMatchObject({ state: 'recording', demo: true });
  vi.advanceTimersByTime(1300);
  expect(pill.view).toMatchObject({ state: 'done', demo: false });
  vi.advanceTimersByTime(700);
  expect(states).toEqual(['recording', 'done', 'idle']);
});

it('does not carry the preview voice into the next dictation', () => {
  const { pill, send } = setup();
  send({ state: 'preview' });
  expect(pill.view.audio).toBe('healthy');
  vi.advanceTimersByTime(5000);
  send({ state: 'idle' });
  send({ state: 'recording' });
  vi.advanceTimersByTime(TAP_DELAY_MS);
  expect(pill.view).toMatchObject({ state: 'recording', audio: 'starting' });
});

it('waits for a speech model, then transcribes, and remembers how long it took', () => {
  const { pill, states, send } = setup();
  send({ state: 'processing', stage: 'transcribing' });
  send({ state: 'loading_local_model' });
  expect(pill.view).toMatchObject({ state: 'loading_model', loading: 'speech', loadMs: 3000 });
  vi.advanceTimersByTime(1800);
  send({ state: 'processing' });
  expect(states).toEqual(['transcribing', 'loading_model', 'transcribing']);
  expect(loads.remember).toHaveBeenCalledWith('speech', 1800);
});

it('goes back to cleaning up after a cleanup model has loaded', () => {
  const { pill, states, send } = setup();
  send({ state: 'processing', stage: 'transcribing' });
  vi.advanceTimersByTime(600);
  send({ stage: 'cleaning' });
  send({ state: 'loading_local_model' });
  expect(pill.view.loading).toBe('cleanup');
  vi.advanceTimersByTime(900);
  send({ state: 'processing' });
  expect(states).toEqual(['transcribing', 'cleaning', 'loading_model', 'cleaning']);
  expect(loads.remember).toHaveBeenCalledWith('cleanup', 900);
});

it('does not learn a load time from a load that failed', () => {
  const { send } = setup();
  send({ state: 'processing', stage: 'transcribing' });
  send({ state: 'loading_local_model' });
  vi.advanceTimersByTime(900);
  send({ state: 'error', message: 'Download the selected local model.' });
  expect(loads.remember).not.toHaveBeenCalled();
});

it('opens for a pointer that stays, and not for one passing by', () => {
  const { pill, send } = setup();
  send({ state: 'handsfree' });
  pill.point(true);
  vi.advanceTimersByTime(60);
  pill.point(false);
  vi.advanceTimersByTime(1000);
  expect(pill.view.open).toBe(false);
  pill.point(true);
  vi.advanceTimersByTime(150);
  expect(pill.view.open).toBe(true);
});

it('does not flicker when the pointer slips off the edge for a moment', () => {
  const { pill, send } = setup();
  send({ state: 'handsfree' });
  pill.point(true);
  vi.advanceTimersByTime(150);
  for (let i = 0; i < 10; i++) {
    pill.point(false);
    vi.advanceTimersByTime(80);
    expect(pill.view.open).toBe(true);
    pill.point(true);
    vi.advanceTimersByTime(80);
  }
  pill.point(false);
  vi.advanceTimersByTime(300);
  expect(pill.view.open).toBe(false);
});

it('stays while it is being read, then leaves', () => {
  const { pill, send } = setup();
  send({ state: 'done' });
  pill.point(true);
  vi.advanceTimersByTime(DONE_MS * 5);
  expect(pill.view).toMatchObject({ state: 'done', open: true });
  pill.point(false);
  vi.advanceTimersByTime(1000);
  expect(pill.view).toMatchObject({ state: 'idle', open: false });
});

it('remembers whether the card lists every step', () => {
  const saved = new Map<string, string>();
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => saved.get(key) ?? null,
    setItem: (key: string, value: string) => { saved.set(key, value); },
  });
  const { pill } = setup();
  const before = pill.view.all;
  pill.toggleAll();
  expect(setup().pill.view.all).toBe(!before);
  pill.toggleAll();
  expect(setup().pill.view.all).toBe(before);
  vi.unstubAllGlobals();
});

it('leaves time to read an error after the pointer has gone', () => {
  const { pill, send } = setup();
  send({ state: 'handsfree' });
  pill.point(true);
  vi.advanceTimersByTime(200);
  send({ state: 'error', message: 'No speech detected' });
  vi.advanceTimersByTime(100);
  pill.point(false);
  vi.advanceTimersByTime(4000);
  expect(pill.view.state).toBe('error');
  vi.advanceTimersByTime(2000);
  expect(pill.view.state).toBe('idle');
});

it('folds up at once, and still leaves in time, once it comes back away from the pointer', () => {
  const { pill, send } = setup();
  send({ state: 'error', message: 'No speech detected' });
  pill.point(true);
  vi.advanceTimersByTime(200);
  expect(pill.view.open).toBe(true);
  pill.leftPointer();
  expect(pill.view.open).toBe(false);
  vi.advanceTimersByTime(4000);
  expect(pill.view.state).toBe('error');
  vi.advanceTimersByTime(2000);
  expect(pill.view.state).toBe('idle');
});

it('goes on counting where a cancelled recording is continued, from wherever that is asked', () => {
  const { pill, send } = setup();
  send({ state: 'handsfree' });
  vi.advanceTimersByTime(7000);
  send({ state: 'cancelled' });
  vi.advanceTimersByTime(3000);
  send({ state: 'handsfree', carried_ms: 7000 });
  expect(performance.now() - pill.view.listeningSince).toBe(7000);
  // A new dictation starts from zero, also right after a cancelled one.
  send({ state: 'cancelled' });
  send({ state: 'handsfree', carried_ms: 0 });
  expect(performance.now() - pill.view.listeningSince).toBe(0);
});

it('moves a window that is already out when the edge changes before the pill is drawn', () => {
  const { pill, invoke, send } = setup();
  // The reveal itself brings its edge, and the window is there already.
  send({ state: 'recording', edge: 'top' });
  expect(invoke).not.toHaveBeenCalledWith('move_pill', expect.anything());
  vi.advanceTimersByTime(TAP_DELAY_MS / 2);
  send({ edge: 'right' });
  expect(invoke).toHaveBeenCalledWith('move_pill', { animate: false });
  vi.advanceTimersByTime(TAP_DELAY_MS);
  expect(pill.view).toMatchObject({ state: 'recording', edge: 'right' });
  // From here on the pill itself makes the trip.
  invoke.mockClear();
  send({ edge: 'bottom' });
  expect(invoke).not.toHaveBeenCalledWith('move_pill', expect.anything());
});

it('knows when the wait for the text began', () => {
  const { pill, send } = setup();
  vi.advanceTimersByTime(60_000);
  send({ state: 'recording' });
  vi.advanceTimersByTime(45_000);
  const stopped = performance.now();
  send({ state: 'processing' });
  vi.advanceTimersByTime(800);
  send({ stage: 'cleaning' });
  expect(pill.view.workingSince).toBe(stopped);
});

it('names who silenced this device while pointed at, and follows who is left', () => {
  const { pill, send } = setup();
  send({ state: 'muted', message: 'Fold and Laptop requested mute' });
  expect(pill.view).toMatchObject({ state: 'muted', open: false });
  vi.advanceTimersByTime(60_000);
  expect(pill.view.state).toBe('muted');
  pill.point(true);
  vi.advanceTimersByTime(150);
  send({ message: 'Fold requested mute' });
  expect(pill.view).toMatchObject({ state: 'muted', open: true, message: 'Fold requested mute' });
});

it('ends a mute, and then leaves from under the pointer', () => {
  const { pill, invoke, send } = setup();
  send({ state: 'muted', message: 'Fold requested mute' });
  pill.point(true);
  vi.advanceTimersByTime(150);
  void pill.unmute();
  expect(invoke).toHaveBeenLastCalledWith('overrule_mutes');
  send({ state: 'unmuted' });
  expect(pill.view).toMatchObject({ state: 'unmuted', open: false });
  vi.advanceTimersByTime(700);
  pill.point(false);
  vi.advanceTimersByTime(100);
  expect(pill.view.state).toBe('idle');
  expect(invoke).toHaveBeenLastCalledWith('hide_dictation_pill', { expectedState: 'unmuted' });
});

it('gives way to a dictation on this device, but not to a tap of its shortcut', () => {
  const { pill, states, send } = setup();
  send({ state: 'muted', message: 'Fold requested mute' });
  send({ state: 'recording' });
  vi.advanceTimersByTime(TAP_DELAY_MS - 1);
  send({ state: 'idle' });
  expect(states).toEqual(['muted', 'idle']);
  send({ state: 'muted', message: 'Fold requested mute' });
  send({ state: 'recording' });
  vi.advanceTimersByTime(TAP_DELAY_MS);
  expect(pill.view.state).toBe('recording');
});
