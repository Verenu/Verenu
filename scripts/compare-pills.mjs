#!/usr/bin/env node
/**
 * Puts the web pill and the native pill side by side.
 *
 *   node scripts/compare-pills.mjs --out DIR [--set states|motion|all] [--browser webkit|chromium] [--only TEXT]
 *
 * Both play the same made-up dictations on the same made-up clock, the real page in a
 * browser and the native pill in its own tests, so each pair shows the same moment.
 * DIR gets the same file names in `web/` and `native/`.
 */
import { spawnSync } from 'node:child_process';
import { mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import * as playwright from 'playwright';
import { createServer } from 'vite';

const root = fileURLToPath(new URL('..', import.meta.url));
const { values: args } = parseArgs({ options: {
  out: { type: 'string' }, set: { type: 'string', default: 'states' }, browser: { type: 'string', default: 'webkit' },
  only: { type: 'string' }, native: { type: 'string' },
} });
if (!args.out) throw new Error('--out is needed');
const out = path.resolve(args.out);

/* ---------- what to play ---------- */
const THEMES = {
  light: { mode: 'light', accent: null },
  dark: { mode: 'dark', accent: null },
  teal: { mode: 'light', accent: '#398E94' },
  tokyo: { mode: 'omarchy', accent: null, omarchy: { name: 'tokyo', mode: 'dark', colors: { background: '#1a1b26', foreground: '#a9b1d6', accent: '#7aa2f7', red: '#f7768e', yellow: '#e0af68' } } },
};

function story(edge, scale) {
  const now = { state: 'idle', context: null, context_is_app: false, cleanup: null, monitor_scale: scale ?? null, edge, message: null, stage: null, carried_ms: 0, steps: [] };
  const seen = { revision: 0, state_revision: 0, context_revision: 0, message_revision: 0, stage_revision: 0 };
  const events = [];
  const made = {
    events,
    more(at, change) {
      Object.assign(now, change);
      seen.revision++;
      if ('state' in change) seen.state_revision = seen.message_revision = seen.revision;
      if ('context' in change) seen.context_revision = seen.revision;
      if ('stage' in change) seen.stage_revision = seen.revision;
      events.push([at, 'snapshot', structuredClone({ ...now, ...seen })]);
      return made;
    },
    state: (at, state, more = {}) => made.more(at, { message: null, stage: null, ...more, state }),
    then: (at, ...event) => { events.push([at, ...event]); return made; },
    talk(from, to, loud = 0.08, voice = true) {
      for (let at = from; at < to; at += 40) {
        const levels = Array.from({ length: 4 }, (_, i) => {
          const s = (at + i * 10) / 1000;
          return loud * (0.04 + Math.max(0, Math.sin(s * 9)) * (0.6 + 0.4 * Math.sin(s * 31)));
        });
        events.push([at, 'voice', levels, voice, levels[3]]);
      }
      return made;
    },
  };
  return made;
}
const step = (id, kind, state, more = {}) => ({ id, kind, service: null, local: false, state, reason: null, age: 900, took: state === 'running' ? null : 640, ...more });
const RECORDED = step(1, 'record', 'done', { took: 2900 });
const WORKED = [RECORDED, step(2, 'transcribe', 'done', { service: 'Groq', took: 480 }), step(3, 'clean', 'running', { service: 'OpenAI' })];
const DONE = [...WORKED.slice(0, 2), step(3, 'clean', 'done', { service: 'OpenAI', took: 610 }), step(4, 'paste', 'done', { service: 'Firefox', took: 90 })];
const FAILED = [RECORDED, step(2, 'transcribe', 'failed', { service: 'xAI', reason: 'timeout', took: 5000 }), step(3, 'transcribe', 'failed', { service: 'Groq', reason: 'empty_response' })];

/** Each is what someone sees once nothing moves but the voice. */
const STATES = {
  recording: (s) => s.state(1, 'recording').talk(21, 2500),
  'recording-context': (s) => s.state(1, 'recording', { context: 'Work email' }).talk(21, 1500),
  'recording-open': (s) => s.state(1, 'recording', { context: 'Work email', cleanup: 'medium' }).talk(21, 2500).then(901, 'hover', true),
  'recording-muted': (s) => s.state(1, 'recording').talk(21, 3500, 0, false),
  handsfree: (s) => s.state(1, 'handsfree').talk(21, 2500),
  'handsfree-hover': (s) => s.state(1, 'handsfree').talk(21, 2500).then(901, 'hover', true).then(1501, 'over', 'confirm'),
  'handsfree-cancel': (s) => s.state(1, 'handsfree').talk(21, 2500).then(901, 'hover', true).then(1501, 'over', 'cancel'),
  'handsfree-muted': (s) => s.state(1, 'handsfree').talk(21, 3500, 0, false),
  'handsfree-weak': (s) => s.state(1, 'handsfree').talk(21, 6500, 0.0005, false),
  app: (s) => s.state(1, 'handsfree', { context: 'Synthetic Notes', context_is_app: true }).talk(21, 2500),
  transcribing: (s) => s.state(1, 'processing', { stage: 'transcribing' }),
  'transcribing-slow': (s) => s.state(1, 'processing', { stage: 'transcribing' }),
  cleaning: (s) => s.state(1, 'processing', { stage: 'cleaning', steps: WORKED }),
  'cleaning-open': (s) => s.state(1, 'processing', { stage: 'cleaning', steps: WORKED }).then(501, 'hover', true),
  loading: (s) => s.state(1, 'loading_local_model', { steps: [RECORDED, step(2, 'load', 'running', { local: true })] }),
  done: (s) => s.state(1, 'processing', { steps: WORKED }).state(501, 'done', { steps: DONE }),
  'done-open': (s) => s.state(1, 'processing', { steps: WORKED }).then(301, 'hover', true).state(501, 'done', { steps: DONE }),
  'done-all': (s) => s.state(1, 'processing', { steps: WORKED }).then(301, 'hover', true).state(501, 'done', { steps: DONE }).then(901, 'press', 'more'),
  error: (s) => s.state(1, 'error', { message: 'HTTP 503 from provider' }),
  'error-open': (s) => s.state(1, 'error', { message: 'The request timed out', steps: FAILED }).then(501, 'hover', true).then(1201, 'over', 'retry'),
  cancelled: (s) => s.state(1, 'cancelled'),
  'cancelled-hover': (s) => s.state(1, 'cancelled').then(501, 'hover', true).then(1201, 'over', 'resume'),
  interrupted: (s) => s.state(1, 'interrupted'),
  'paste-failed': (s) => s.state(1, 'paste_failed', { message: 'Not pasted' }).then(501, 'hover', true).then(1201, 'over', 'copy'),
  copied: (s) => s.state(1, 'copied', { message: 'Copied last dictation' }),
  warning: (s) => s.state(1, 'clipboard_warning', { message: 'Hold to talk' }),
  silenced: (s) => s.state(1, 'muted', { message: 'Fold requested mute' }),
  'silenced-hover': (s) => s.state(1, 'muted', { message: 'Fold requested mute' }).then(501, 'hover', true).then(1201, 'over', 'unmute'),
  'silenced-by-two': (s) => s.state(1, 'muted', { message: 'Fold and MonkesMac requested mute' }).then(501, 'hover', true),
  unmuted: (s) => s.state(1, 'muted', { message: 'Fold requested mute' }).state(1001, 'unmuted'),
};
const SHOT = { 'recording-context': 1200, 'recording-muted': 3200, 'handsfree-muted': 3200, 'handsfree-weak': 6400, transcribing: 1200, done: 1100, 'done-open': 1300, 'done-all': 1600, unmuted: 1600 };

function states() {
  const list = [];
  const add = (name, edge, theme, ratio, scale) => {
    const script = STATES[name](story(edge, scale));
    list.push({ name: [name, edge, theme, `${ratio}x${scale && scale !== ratio ? `-on-${scale}` : ''}`].join('.'), ratio, runs: 99, fails: [], theme: THEMES[theme], events: script.events, shots: [SHOT[name] ?? 2400] });
  };
  for (const name of Object.keys(STATES)) for (const theme of ['light', 'dark']) add(name, 'bottom', theme, 2);
  for (const name of Object.keys(STATES)) add(name, 'bottom', 'dark', 1);
  for (const edge of ['top', 'left', 'right']) for (const name of ['recording', 'recording-open', 'handsfree', 'handsfree-muted', 'transcribing-slow', 'cleaning-open', 'error', 'error-open', 'silenced-hover']) add(name, edge, edge === 'top' ? 'light' : 'dark', 2);
  for (const ratio of [1.25, 1.5, 3]) for (const name of ['recording', 'handsfree', 'cleaning-open', 'error']) add(name, 'bottom', 'light', ratio);
  for (const name of ['recording', 'handsfree', 'error']) add(name, 'bottom', 'dark', 2, 1.5);
  for (const theme of ['teal', 'tokyo']) for (const name of ['recording', 'handsfree-muted', 'error-open', 'done']) add(name, 'bottom', theme, 2);
  return list;
}

/** The sessions of `nativeParity.test.ts`, every other frame. */
function motion() {
  const recorded = JSON.parse(readFileSync(path.join(root, 'src-tauri/src/pipeline/native_pill/golden.json'), 'utf8'));
  return recorded.filter((one) => one.name).map(({ name, runs, fails, events, end }, i) => ({
    name: `${String(i + 1).padStart(2, '0')}-${name.replace(/[^a-z]+/gi, '-')}`, ratio: 2, runs, fails, events,
    theme: i % 2 ? THEMES.light : THEMES.dark,
    shots: Array.from({ length: Math.floor(end / 32) }, (_, n) => (n + 1) * 32),
  }));
}

/* ---------- the page ---------- */
/** Runs in the page before it: a made-up Verenu, and later a made-up clock. */
function pretend({ theme, runs, fails }) {
  localStorage.setItem('verenu:pill-runs', String(runs));
  window.__failing = fails;
  let id = 0;
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: 'pill' }, currentWebview: { label: 'pill' } },
    transformCallback: () => ++id,
    unregisterCallback() {},
    invoke: async (command, args) => {
      if (window.__failing.includes(command)) throw new Error('no');
      if (command === 'get_omarchy_theme') return theme.omarchy ?? null;
      if (command === 'get_setting') return { appearance_mode: theme.mode, accent_color: theme.accent, custom_theme: theme.custom ?? null }[args.key] ?? null;
      if (command === 'plugin:event|listen') return ++id;
      return null;
    },
  };
  window.__startClock = () => {
    let now = 0;
    let next = 0;
    const waiting = new Map();
    const add = (at, run) => { waiting.set(++next, { at, run }); return next; };
    window.setTimeout = (run, ms = 0, ...rest) => add(now + Math.max(1, ms), () => run(...rest));
    window.requestAnimationFrame = (run) => add(now + 16 - (now % 16), () => run(now));
    window.clearTimeout = window.cancelAnimationFrame = (which) => void waiting.delete(which);
    performance.now = () => now;
    const settle = () => new Promise((done) => { const { port1, port2 } = new MessageChannel(); port1.onmessage = () => done(); port2.postMessage(0); });
    window.__to = async (end) => {
      while (true) {
        const due = [...waiting].filter(([, one]) => one.at <= end).sort(([a, x], [b, y]) => x.at - y.at || a - b)[0];
        if (!due) break;
        waiting.delete(due[0]);
        now = Math.max(now, due[1].at);
        due[1].run();
        await settle();
      }
      now = end;
    };
    const { engine, controller } = window.__pill;
    const press = { dismiss: () => controller.dismiss(), cancel: controller.cancel, confirm: controller.confirm, retry: controller.act, resume: controller.act, copy: controller.act, more: () => controller.toggleAll(), sign: () => {} };
    window.__happen = async ([kind, ...rest]) => {
      if (kind === 'snapshot') controller.receive(rest[0]);
      if (kind === 'voice') { engine.hear(rest[0], rest[1] ?? undefined); controller.audioLevel(rest[2]); }
      if (kind === 'hover') { document.querySelector('.pill').classList.toggle('near', rest[0]); controller.point(rest[0]); }
      if (kind === 'speech') controller.speechDetected();
      if (kind === 'cleared') controller.captureCleared();
      if (kind === 'press') void press[rest[0]]();
      await settle();
    };
  };
}

async function web(scripts, folder) {
  const server = await createServer({ root, logLevel: 'error', server: { port: 0, strictPort: false, hmr: false, watch: null } });
  await server.listen();
  const url = `http://localhost:${server.httpServer.address().port}/pill.html`;
  const browser = await playwright[args.browser].launch({ executablePath: process.env.PILL_BROWSER || undefined });
  try {
    for (const script of scripts) {
      const context = await browser.newContext({ viewport: { width: 400, height: 200 }, deviceScaleFactor: script.ratio, colorScheme: 'light' });
      const page = await context.newPage();
      page.on('pageerror', (error) => console.error(`${script.name}: ${error.message}`));
      await page.addInitScript(pretend, script);
      await page.goto(url);
      await page.waitForFunction(() => window.__pill && document.fonts.status === 'loaded' && document.fonts.size > 0);
      await page.evaluate(async () => {
        await document.fonts.load('500 12px "Inter Variable"');
        await document.fonts.ready;
        await new Promise((done) => setTimeout(done, 60));
        window.__startClock();
      });
      const events = [...script.events];
      let over = null;
      for (const shot of script.shots) {
        while (events[0]?.[0] <= shot) {
          const [at, ...event] = events.shift();
          await page.evaluate((at) => window.__to(at), at);
          if (event[0] === 'over') over = event[1];
          else if (event[0] === 'reduced') await page.emulateMedia({ reducedMotion: event[1] ? 'reduce' : 'no-preference' });
          else await page.evaluate((event) => window.__happen(event), event);
        }
        await page.evaluate((at) => window.__to(at), shot);
        if (over) {
          const box = await page.locator(`.control.${over}`).boundingBox();
          await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
          await page.waitForTimeout(250);
        }
        await page.screenshot({ path: path.join(folder, `${script.name}-${String(shot).padStart(5, '0')}.png`), omitBackground: true });
      }
      await context.close();
      process.stdout.write('.');
    }
  } finally {
    await browser.close();
    await server.close();
  }
  process.stdout.write('\n');
}

const sets = { states, motion, all: () => [...states(), ...motion()] };
const scripts = sets[args.set]().filter((script) => !args.only || script.name.includes(args.only));
for (const folder of ['web', 'native']) {
  rmSync(path.join(out, folder), { recursive: true, force: true });
  mkdirSync(path.join(out, folder), { recursive: true });
}
const list = path.join(out, 'scripts.json');
writeFileSync(list, JSON.stringify(scripts));
const [command, ...rest] = args.native?.split(' ') ?? [process.execPath, 'scripts/cargo-jobs.mjs', 'test', '--manifest-path', 'src-tauri/Cargo.toml', '--lib', 'native_pill::golden::gallery', '--', '--ignored', '--nocapture'];
const native = spawnSync(command, rest, { cwd: root, stdio: ['ignore', 'inherit', 'inherit'], env: { ...process.env, PILL_GALLERY: list, PILL_GALLERY_OUT: path.join(out, 'native') } });
if (native.status !== 0) throw new Error('The native pill could not be painted');
await web(scripts, path.join(out, 'web'));
console.log(`${scripts.length} sessions, ${scripts.reduce((sum, one) => sum + one.shots.length, 0)} pairs in ${out}`);
