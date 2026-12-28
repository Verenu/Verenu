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
    cleanup: null as string | null, edge: 'left', monitor_scale: 1.25,
    state_revision: 0, context_revision: 0, message_revision: 0, stage_revision: 0 };
  const send = (update: Partial<typeof snapshot>) => {
    revision++;
    Object.assign(snapshot, update);
    if (update.state !== undefined) {
      snapshot.state_revision = snapshot.message_revision = revision;
      if (update.message === undefined) snapshot.message = null;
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
  expect(pill.view).toMatchObject({ state: 'error', message: 'Nothing transcribed' });
  invoke.mockRejectedValueOnce(new Error('Already recording'));
  await pill.act();
  expect(pill.view.state).toBe('idle');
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
