/**
 * The desktop pill is drawn natively from a Rust port of this folder. This plays
 * scripted dictations through the page's pill and keeps what it did, and
 * `src-tauri/src/pipeline/native_pill/golden.rs` holds the port to it.
 *
 * After an intended change: `UPDATE_PILL_GOLDEN=1 npx vitest run src/lib/pill/nativeParity.test.ts`,
 * then make the same change in Rust.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { readFileSync, writeFileSync } from 'node:fs';
import { createPillController, isListening, type PillCommand, type PillView } from './controller';
import { createPillEngine, ROWS, type PillElements } from './engine';
import { BUTTONS } from './layout';
import { noticeOf } from './notices';

const FILE = 'src-tauri/src/pipeline/native_pill/golden.json';
/** Set to look at every frame, for finding where two pills begin to differ. */
const DENSE = process.env.PILL_GOLDEN_DENSE;
const EVERY = DENSE ? 1 : 24;
const FRAME_MS = 16;

type Event =
  | ['snapshot', Record<string, unknown>]
  | ['voice', levels: number[], voice: boolean | null, raw: number]
  | ['hover', boolean]
  | ['speech'] | ['cleared']
  | ['press', (typeof BUTTONS)[number]]
  | ['reduced', boolean];
type Scenario = { name: string; ratio: number; runs: number; fails?: PillCommand[]; events: [at: number, ...Event][]; end: number };

/** Builds the updates that `pill.rs` would publish. */
function story(name: string, options: Partial<Pick<Scenario, 'ratio' | 'runs' | 'fails'>> & { edge?: string; scale?: number } = {}) {
  const now = { state: 'idle', context: null as string | null, context_is_app: false, cleanup: null as string | null, monitor_scale: options.scale ?? null, edge: options.edge ?? 'bottom', message: null as string | null, stage: null as string | null, carried_ms: 0, steps: [] as Record<string, unknown>[] };
  const seen = { revision: 0, state_revision: 0, context_revision: 0, message_revision: 0, stage_revision: 0 };
  const events: Scenario['events'] = [];
  const publish = (at: number, change: Partial<typeof now>) => {
    Object.assign(now, change);
    seen.revision++;
    if ('state' in change) seen.state_revision = seen.revision;
    if ('state' in change || 'message' in change) seen.message_revision = seen.revision;
    if ('context' in change) seen.context_revision = seen.revision;
    if ('stage' in change) seen.stage_revision = seen.revision;
    events.push([at, 'snapshot', JSON.parse(JSON.stringify({ ...now, ...seen }))]);
  };
  const made = {
    publish,
    state: (at: number, state: string, more: Partial<typeof now> = {}) => { publish(at, { message: null, stage: null, ...more, state }); return made; },
    more: (at: number, change: Partial<typeof now>) => { publish(at, change); return made; },
    then: (at: number, ...event: Event) => { events.push([at, ...event]); return made; },
    /** A voice that comes and goes, 40 ms at a time. */
    talk(from: number, to: number, loud = 0.08, voice: boolean | null = true) {
      for (let at = from; at < to; at += 40) {
        const levels = Array.from({ length: 4 }, (_, i) => {
          const s = (at + i * 10) / 1000;
          return Number((loud * (0.04 + Math.max(0, Math.sin(s * 9)) * (0.6 + 0.4 * Math.sin(s * 31)))).toFixed(6));
        });
        events.push([at, 'voice', levels, voice, levels[3]]);
      }
      return made;
    },
    end: (end: number): Scenario => ({
      name, ratio: options.ratio ?? 1, runs: options.runs ?? 99, fails: options.fails,
      events: events.map((event, i) => [event, i] as const).sort(([a, i], [b, j]) => a[0] - b[0] || i - j).map(([event]) => event), end,
    }),
  };
  return made;
}

const step = (id: number, kind: string, state: string, age: number, more: Record<string, unknown> = {}) =>
  ({ id, kind, service: null, local: false, state, reason: null, age, took: state === 'running' ? null : 300, ...more });
const RECORDED = step(1, 'record', 'done', 3000, { took: 2900 });

/* Everything from outside happens at odd times and frames at even ones, so nothing ever ties. */
const SCENARIOS: Scenario[] = [
  story('a dictation with a new context', { runs: 3 })
    .state(1, 'recording').more(11, { context: 'Work', cleanup: 'medium' }).talk(21, 2401).then(301, 'speech')
    .then(2001, 'hover', true).then(2801, 'hover', false)
    .state(3301, 'processing', { stage: 'transcribing', steps: [RECORDED] })
    .more(3401, { steps: [RECORDED, step(2, 'transcribe', 'running', 0, { service: 'Groq' })] })
    .then(3501, 'hover', true)
    .more(3901, { stage: 'cleaning', steps: [RECORDED, step(2, 'transcribe', 'done', 500, { service: 'Groq', took: 480 }), step(3, 'clean', 'running', 0, { service: 'OpenAI' })] })
    .then(4201, 'press', 'more')
    .more(4601, { stage: 'pasting' })
    .state(4801, 'done', { steps: [RECORDED, step(2, 'transcribe', 'done', 1400, { service: 'Groq', took: 480 }), step(3, 'clean', 'done', 900, { service: 'OpenAI', took: 600 }), step(4, 'paste', 'done', 200, { service: 'Firefox', took: 90 })] })
    .then(5201, 'hover', false).end(7600),
  story('hands-free on a scaled screen, then cancelled and resumed', { scale: 1.5, ratio: 2 })
    .state(1, 'handsfree', { context: 'Everywhere' }).talk(21, 1701, 0.02, null)
    .then(901, 'hover', true).then(1501, 'hover', false).then(1801, 'press', 'cancel')
    .state(1851, 'cancelled', { context: null }).then(2101, 'hover', true).then(2901, 'hover', false).then(3101, 'press', 'resume')
    .state(3151, 'handsfree', { carried_ms: 1800 }).then(3401, 'hover', true).then(4001, 'press', 'confirm')
    .state(4041, 'processing').then(4101, 'hover', false).state(5001, 'done').end(7200),
  story('a silent microphone, then a weak one')
    .state(1, 'recording').talk(21, 2001, 0, false).talk(2021, 7401, 0.004, false).then(5501, 'hover', true).then(6501, 'hover', false)
    .state(7601, 'error', { message: 'This recording did not send any audio' }).then(8001, 'hover', true).then(8601, 'press', 'dismiss')
    .state(8641, 'idle').end(9400),
  story('nobody is heard while hands-free on the left', { edge: 'left' })
    .state(1, 'handsfree').talk(21, 5001, 0.0005, false).then(4201, 'hover', true)
    .more(4901, { edge: 'bottom' }).then(5601, 'hover', true).state(6201, 'idle').end(7000),
  story('from edge to edge', { runs: 0 })
    .state(1, 'recording', { context: 'Mail' }).talk(21, 6001).more(1301, { edge: 'right' }).more(2901, { edge: 'top' }).more(3101, { edge: 'left' }).more(4301, { edge: 'right' })
    .state(5201, 'processing', { stage: 'transcribing' }).more(5601, { edge: 'bottom' }).more(6601, { stage: 'cleaning' }).more(6801, { edge: 'left' }).state(8201, 'idle').end(9000),
  story('a slow local model, and one service after another', { edge: 'top' })
    .state(1, 'recording').state(901, 'processing', { steps: [RECORDED] }).then(1001, 'hover', true)
    .state(1301, 'loading_local_model', { steps: [RECORDED, step(2, 'load', 'running', 0, { local: true })] })
    .state(4501, 'processing', { stage: 'transcribing', steps: [RECORDED, step(2, 'load', 'done', 3200, { local: true, took: 3150 }), step(3, 'transcribe', 'running', 10, { local: true })] })
    .more(5301, { steps: [RECORDED, step(3, 'transcribe', 'failed', 800, { local: true, reason: 'empty_response' }), step(4, 'transcribe', 'running', 0, { service: 'xAI' })] })
    .more(5901, { steps: [RECORDED, step(3, 'transcribe', 'failed', 1400, { local: true, reason: 'empty_response' }), step(4, 'transcribe', 'running', 600, { service: 'xAI' }), step(5, 'transcribe', 'running', 0, { service: 'Groq' })] })
    .then(6101, 'press', 'more')
    .state(7001, 'error', { message: 'x', steps: [RECORDED, step(3, 'transcribe', 'failed', 2400, { local: true, reason: 'empty_response' }), step(4, 'transcribe', 'failed', 1700, { service: 'xAI', reason: 'timeout' })] })
    .end(8600),
  story('a retry that fails at once', { edge: 'right', fails: ['retry_transcription'] })
    .state(1, 'error', { message: 'HTTP 503 from provider' }).then(701, 'hover', true).then(1401, 'press', 'retry')
    .state(1421, 'processing').state(1501, 'error', { message: 'The request timed out' }).then(2601, 'hover', false).then(3001, 'press', 'retry').end(4400),
  story('another app records, and its name is long')
    .state(1, 'handsfree', { context: 'A very long name of an application that takes more than one line of the pill to show', context_is_app: true })
    .talk(21, 1501).then(701, 'hover', true).more(1601, { edge: 'left' }).state(3001, 'idle').end(3800),
  story('a website records twice, and is named both times')
    .state(1, 'handsfree', { context: 'Browser: claude.ai', context_is_app: true }).talk(21, 2401).then(2001, 'hover', true).then(2301, 'hover', false)
    .state(2501, 'processing', { stage: 'transcribing' }).state(3001, 'idle', { context: null, context_is_app: false })
    .state(3601, 'handsfree', { context: 'Browser: claude.ai', context_is_app: true }).talk(3621, 5701).state(5801, 'idle', { context: null, context_is_app: false }).end(6600),
  story('a paste that fails, and a copy')
    .state(1, 'paste_failed', { message: 'Partly pasted' }).then(501, 'hover', true).then(1301, 'press', 'copy').then(1801, 'hover', false)
    .state(4401, 'copied', { message: 'Copied last dictation' }).state(5201, 'interrupted').then(5701, 'cleared').end(6600),
  story('reduced motion')
    .then(1, 'reduced', true).state(3, 'recording', { context: 'Notes' }).talk(21, 1901).then(901, 'hover', true).more(1501, { edge: 'left' })
    .state(2101, 'processing', { stage: 'transcribing' }).more(2901, { stage: 'cleaning' }).more(3301, { edge: 'top' }).state(4401, 'done').end(6400),
  story('the preview in Settings', { edge: 'left' })
    .state(1, 'preview', { edge: 'left' }).more(171, { edge: 'bottom' }).end(4000),
  story('another device silences this one, and a click ends it')
    .state(1, 'muted', { message: 'Fold requested mute' }).then(601, 'hover', true)
    .more(1201, { message: 'Fold and Laptop requested mute' }).then(1901, 'hover', false).more(2201, { message: 'Laptop requested mute' }).then(2401, 'hover', true)
    .then(2901, 'press', 'unmute').state(2921, 'unmuted').then(3601, 'hover', false).end(4600),
  story('a dictation on a silenced device', { edge: 'right', scale: 1.25, ratio: 1.25 })
    .state(1, 'muted', { message: 'A device with a name that is far too long for a pill requested mute' }).then(401, 'hover', true)
    .state(1001, 'recording').state(1061, 'idle').state(1401, 'muted', { message: 'Fold requested mute' })
    .state(2001, 'recording').talk(2021, 3001).state(3001, 'idle').state(3601, 'muted', { message: 'Fold requested mute' }).more(4001, { edge: 'top' }).then(4601, 'hover', true).state(5201, 'idle').end(6000),
  story('silenced with reduced motion', { edge: 'left' })
    .then(1, 'reduced', true).state(3, 'muted', { message: 'Fold requested mute' }).then(501, 'hover', true).state(1201, 'unmuted').end(2600),
  story('a tap that never shows, and a quick second dictation')
    .state(1, 'recording').state(101, 'idle').state(301, 'recording').talk(321, 901).state(901, 'processing').state(1001, 'done').state(1301, 'recording').talk(1321, 1901).state(1901, 'idle').end(2800),
];

const MESSAGES = [
  '', 'Too short', 'no text left', 'No text was left after cleanup', 'Hold to talk', 'HTTP 401', 'status: 403 Forbidden', 'status=429 from Groq', 'HTTP 404', 'HTTP 413', 'HTTP 422 x', 'http 5000', 'HTTP 504',
  'AUTH_401 provider=Groq category=invalid_or_revoked_key', 'AUTH_401 provider=OpenAI category=scope_or_account_restriction', 'AUTH_401', 'auth_401 provider=x', 'Quota exceeded for OpenRouter', 'quota reached',
  'Another local model download is running', 'nothing was transcribed: too quiet', 'too quiet', 'sqlite: database disk image is malformed', 'keychain verification failed', 'secret service locked', 'keystore', 'No active recording', 'recording thread died',
  'downloaded update installer is missing', 'os error 2', 'os error 13', 'timed out', 'connection refused', 'no choices in response', 'thread panicked', 'lock is poisoned', 'channel was closed', 'command x not found',
  'Something odd request_id=abc123 happened', 'Broken   gaps\there', 'A provider said no, providers often do', 'x body_preview={"a":1}', 'fine — recent runtime log: secret', 'Cleanup failed: nobody knows', 'cleanup failed',
  'The recording is too old to retry', 'Dictation is already running', 'Microphone input stopped', 'No internet connection', 'Audio fell behind', 'Verenu could not read the answer', 'The provider rejected the request',
  'Failed to save transcription', 'Failed to prepare recording', 'Inserted without cleanup', 'Enter was not pressed', 'There was no text to send', 'No text in clipboard', 'Failed to copy', 'Nothing to copy', 'Copied. Press Ctrl+V',
  'no microphone detected', 'device or resource busy', 'snd_pcm_open', 'microphone permission', 'accessibility permission', 'no saved api key', 'mdns failed', 'x'.repeat(40) + ' ' + 'word '.repeat(150), 'Kopiert: fertig',
];

const color = { body: 'rgb(255, 255, 255)', line: 'rgba(17, 17, 16, 0.24)', ink: 'rgb(17, 17, 16)', voice: 'rgb(79, 127, 216)', danger: 'rgb(185, 28, 28)', warning: 'rgb(168, 90, 8)' };
/** Widths that need no font. The port measures the same way in its test. */
const measureText = (text: string) => ({ width: [...text].reduce((sum, letter) => sum + ('il.,’ '.includes(letter) ? 3.25 : letter === letter.toLowerCase() ? 6.5 : 8.25), 0) });

const node = () => ({
  style: { setProperty() {} }, dataset: {} as Record<string, string>, classList: { toggle() {}, add() {}, remove() {} }, textContent: '', disabled: false, tabIndex: 0, setAttribute() {},
}) as unknown as HTMLButtonElement;

let motion: { matches: boolean; tell: () => void };

function play(scenario: Scenario) {
  const context = new Proxy({ measureText }, { get: (target, key) => (key in target ? target[key as 'measureText'] : () => {}), set: () => true });
  const canvas = () => Object.assign(node(), { getContext: () => context, width: 0, height: 0 });
  vi.stubGlobal('document', { createElement: canvas });
  motion = { matches: false, tell: () => {} };
  vi.stubGlobal('window', {
    devicePixelRatio: scenario.ratio,
    matchMedia: (query: string) => query.includes('reduced-motion')
      ? { get matches() { return motion.matches; }, addEventListener: (_: string, tell: () => void) => { motion.tell = tell; }, removeEventListener() {} }
      : { matches: true, addEventListener() {}, removeEventListener() {} },
  });
  const tones = Object.fromEntries(Object.keys(color).map((name) => [name, { name }])) as unknown as PillElements['tones'];
  vi.stubGlobal('getComputedStyle', (element: { name?: keyof typeof color }) => (element.name ? { color: color[element.name] } : { fontFamily: 'Test', fontSize: '12.5px' }));
  // Every 16 ms, whoever asks.
  vi.stubGlobal('requestAnimationFrame', (tick: (now: number) => void) =>
    setTimeout(() => tick(Math.round(performance.now())), FRAME_MS - (Math.round(performance.now()) % FRAME_MS)));
  vi.stubGlobal('cancelAnimationFrame', clearTimeout);
  const saved = new Map<string, string>();
  vi.stubGlobal('localStorage', { getItem: (key: string) => saved.get(key) ?? null, setItem: (key: string, value: string) => saved.set(key, value) });

  const el: PillElements = {
    stage: node(), pill: node(), ink: canvas() as unknown as HTMLCanvasElement, inner: node(), tones,
    words: Array.from({ length: 4 }, node),
    rows: Array.from({ length: ROWS }, () => ({ row: node(), text: node(), time: node() })),
    buttons: Object.fromEntries(BUTTONS.map((name) => [name, node()])) as PillElements['buttons'],
  };
  const said: unknown[] = [];
  const at = () => Math.round(performance.now());
  let runs = scenario.runs;
  let shown: PillView['state'] = 'idle';
  const invoke = (command: PillCommand, args?: Record<string, unknown>) => {
    said.push([at(), command, ...(command === 'hide_dictation_pill' ? [args!.expectedState] : command === 'move_pill' ? [args!.animate] : [])]);
    return scenario.fails?.includes(command) ? Promise.reject(new Error('no')) : Promise.resolve();
  };
  const engine = createPillEngine(el, {
    onRest: ({ rect, interactive, text }) => said.push([at(), 'rest', [rect.x, rect.y, rect.width, rect.height].map(near), interactive, text]),
    onEdge: (animate) => { controller.leftPointer(); void invoke('move_pill', { animate }); },
    onHidden: () => said.push([at(), 'hidden']),
    explain: () => runs <= 10,
  });
  const controller = createPillController({
    invoke, listen: () => engine.listen(),
    change: (view) => {
      if (view.state === 'transcribing' && isListening(shown)) runs++;
      shown = view.state;
      engine.show({ ...view });
    },
  });
  engine.show(controller.view);
  engine.readTheme();

  const frames: unknown[] = [];
  let count = 0;
  let last: (number | string)[] = [];
  const look = () => {
    const now = [
      ...[...engine.springs.position].map(near),
      ...el.words.map((word) => word.textContent!), ...el.rows.flatMap(({ row, text, time }) => [text.textContent!, time.textContent!, row.dataset.tone ?? 'ink']),
    ];
    // Only what changed, or the file would be mostly the same numbers.
    const changed = now.flatMap((value, i) => (value === last[i] ? [] : [[i, value]]));
    last = now;
    frames.push([at(), changed]);
  };
  const press = {
    dismiss: () => controller.dismiss(), cancel: controller.cancel, confirm: controller.confirm,
    retry: controller.act, resume: controller.act, copy: controller.act, more: () => controller.toggleAll(), sign: () => {}, unmute: controller.unmute,
  };
  const events = [...scenario.events];
  return (async () => {
    for (let now = 1; now <= scenario.end; now++) {
      await vi.advanceTimersByTimeAsync(1);
      while (events[0]?.[0] === now) {
        const [, kind, ...rest] = events.shift()! as [number, string, ...never[]];
        if (kind === 'snapshot') controller.receive(rest[0]);
        if (kind === 'voice') { engine.hear(rest[0], rest[1] ?? undefined); controller.audioLevel(rest[2]); }
        if (kind === 'hover') controller.point(rest[0]);
        if (kind === 'speech') controller.speechDetected();
        if (kind === 'cleared') controller.captureCleared();
        if (kind === 'press') void press[rest[0] as keyof typeof press]();
        if (kind === 'reduced') { motion.matches = rest[0]; motion.tell(); }
        await vi.advanceTimersByTimeAsync(0);
      }
      if (now % FRAME_MS === 0 && count++ % EVERY === 0) look();
    }
    engine.destroy();
    controller.destroy();
    return { ...scenario, fails: scenario.fails ?? [], said, frames };
  })();
}
const near = (value: number) => Number(value.toFixed(4)) + 0;

beforeEach(() => { vi.useFakeTimers({ now: 0, toFake: ['setTimeout', 'clearTimeout', 'performance'] }); });
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

describe('the page\'s pill, which the native one has to match', () => {
  it('still does what the native one was checked against', async () => {
    const scenarios = [];
    for (const scenario of SCENARIOS) {
      vi.clearAllTimers();
      vi.useFakeTimers({ now: 0, toFake: ['setTimeout', 'clearTimeout', 'performance'] });
      scenarios.push(await play(scenario));
      vi.useRealTimers();
    }
    const states = ['error', 'clipboard_warning', 'copied'] as const;
    const notices = states.flatMap((state) => MESSAGES.map((message) => [state, message, noticeOf({ state, message, copied: false, steps: [] })]));
    const lines = [...scenarios.map((one) => JSON.stringify(one)), JSON.stringify({ notices })];
    const text = `[\n${lines.join(',\n')}\n]\n`;
    if (DENSE) return writeFileSync(DENSE, text);
    if (process.env.UPDATE_PILL_GOLDEN) writeFileSync(FILE, text);
    expect(text === readFileSync(FILE, 'utf8'), 'The pill moved differently. See the top of this file.').toBe(true);
  }, 60_000);
});
