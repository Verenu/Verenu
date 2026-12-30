#!/usr/bin/env node
/**
 * Measures what a release build of Verenu costs in memory, the same way on
 * Linux, Windows and macOS: a private profile, a mock provider, and four states
 * of the whole process tree. Read docs/MEMORY.md before comparing numbers.
 */
import { spawn } from 'node:child_process';
import { createHash, createHmac, randomBytes } from 'node:crypto';
import { cpSync, existsSync, mkdirSync, mkdtempSync, openSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { cpus, release, tmpdir, totalmem } from 'node:os';
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { platformTools } from './memory/platform.mjs';
import { STATES, summarize, table } from './memory/report.mjs';

const usage = `Usage: node scripts/measure-memory.mjs --app PATH [--app PATH ...]

  --app PATH        release executable. Several are measured in turns, run by run
  --runs N          launches per app (default 5)
  --open-ms N       wait with the window open before measuring (default 20000)
  --tray-ms N       wait after closing the window (default 30000)
  --idle-ms N       wait after the dictation for the last state (default 180000)
  --dictations N    dictations before the third state (default 1)
  --speak-ms N      length of each dictation (default 3000)
  --history N       made-up history entries in the profile (default 2000)
  --setting K=JSON  extra setting for the profile, can be repeated
  --play COMMAND    shell command that feeds a virtual microphone during the run.
                    It has to stay in the foreground, or it is left running afterwards
  --skip-dictation  for machines without any microphone. States 3 and 4 are left out
  --out FILE        write every sample as JSON
  --keep DIR        keep profiles and logs in a new folder in here
`;

const { values: args } = parseArgs({
  options: {
    app: { type: 'string', multiple: true }, runs: { type: 'string', default: '5' },
    'open-ms': { type: 'string', default: '20000' }, 'tray-ms': { type: 'string', default: '30000' },
    'idle-ms': { type: 'string', default: '180000' }, dictations: { type: 'string', default: '1' },
    'speak-ms': { type: 'string', default: '3000' }, history: { type: 'string', default: '2000' },
    setting: { type: 'string', multiple: true, default: [] }, play: { type: 'string' },
    'skip-dictation': { type: 'boolean', default: false }, out: { type: 'string' }, keep: { type: 'string' },
    help: { type: 'boolean', default: false },
  },
});
if (args.help || !args.app?.length) {
  console.log(usage);
  process.exit(args.help ? 0 : 2);
}
const number = (name) => {
  const value = Number(args[name]);
  if (!Number.isSafeInteger(value) || value < 0) throw new Error(`--${name} must be a whole number`);
  return value;
};
const counts = Object.fromEntries(['runs', 'open-ms', 'tray-ms', 'idle-ms', 'dictations', 'speak-ms', 'history'].map((name) => [name, number(name)]));

const here = path.dirname(fileURLToPath(import.meta.url));
const MOCK_TEXT = 'This sentence comes from the mock provider.';

/** Speaks just enough of the OpenAI format for transcription and cleanup. */
async function startProvider() {
  const seen = { transcriptions: 0, cleanups: 0 };
  const server = createServer((request, response) => {
    request.resume();
    request.on('end', () => {
      const speech = request.url.endsWith('/audio/transcriptions');
      if (speech) seen.transcriptions++;
      else if (request.url.endsWith('/chat/completions')) seen.cleanups++;
      response.setHeader('content-type', 'application/json');
      response.end(JSON.stringify(speech ? { text: MOCK_TEXT } : {
        id: 'mock', object: 'chat.completion', model: 'mock-cleanup',
        choices: [{ index: 0, finish_reason: 'stop', message: { role: 'assistant', content: MOCK_TEXT } }],
        usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 },
      }));
    });
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  return { seen, port: server.address().port, close: () => server.close() };
}

/** Reads the versions from the source, so the mock provider is allowed to answer. */
const legal = (name) => new RegExp(`const ${name}: &str = "([^"]+)"`).exec(readFileSync(path.join(here, '../src-tauri/src/legal_consent.rs'), 'utf8'))[1];

function settingsFor(port) {
  const provider = 'custom:00000000-0000-4000-8000-000000000001';
  return {
    setup_complete: true, analytics_enabled: false,
    // Only for this made-up profile. It has no install ID and service checks are off, so no acceptance is ever sent.
    legal_accepted_terms_version: legal('TERMS_VERSION'), legal_accepted_privacy_version: legal('PRIVACY_VERSION'),
    verenu_service_checks_enabled: false,
    model_details_online: false, sync_enabled: false, autostart_enabled: false, beta_updates_enabled: false,
    play_start_stop_sounds: false, duck_audio: false, mute_audio: false, pause_media_during_dictation: false,
    cleanup_cache_enabled: false, auto_learn_enabled: false, history_retention: 'Forever',
    custom_providers: [{
      id: provider, name: 'Mock', protocol: 'openai', base_url: `http://127.0.0.1:${port}/v1`, requires_key: false,
      supports_transcription: true, supports_cleanup: true,
      transcription_models: ['mock-speech'], cleanup_models: ['mock-cleanup'],
    }],
    transcription_provider: provider, transcription_model: 'mock-speech', transcription_default_model: 'mock-speech',
    cleanup_provider: provider, cleanup_model: 'mock-cleanup', cleanup_default_model: 'mock-cleanup', cleanup_enabled: true,
    ...Object.fromEntries(args.setting.map((pair) => {
      const at = pair.indexOf('=');
      return [pair.slice(0, at), JSON.parse(pair.slice(at + 1))];
    })),
  };
}

const token = randomBytes(32).toString('hex');

async function writeGrant(data) {
  const { DatabaseSync } = await import('node:sqlite');
  const file = path.join(data, 'agent-grants.db');
  writeFileSync(file, '', { mode: 0o600 });
  const db = new DatabaseSync(file);
  db.exec(`CREATE TABLE agent_persistent_grants (digest BLOB PRIMARY KEY, scopes TEXT NOT NULL, actor_id TEXT NOT NULL,
    name TEXT NOT NULL DEFAULT 'Agent', kind TEXT NOT NULL DEFAULT 'agent', created_at INTEGER, last_used_at INTEGER)`);
  db.prepare("INSERT INTO agent_persistent_grants VALUES (?, '[\"dictation\"]', 'memory-check', 'Memory check', 'app', ?, NULL)")
    .run(createHash('sha256').update(token).digest(), Date.now());
  db.close();
}

async function writeHistory(data, count) {
  const { DatabaseSync } = await import('node:sqlite');
  const db = new DatabaseSync(path.join(data, 'verenu.db'));
  const words = 'the quick synthetic sentence was made up for a memory check and says nothing about anyone'.split(' ');
  const add = db.prepare("INSERT INTO transcriptions (raw_text, clean_text, words, duration_ms, api_used, created_at) VALUES (?, ?, ?, ?, 'Mock', datetime('now', ?))");
  db.exec('BEGIN');
  for (let i = 0; i < count; i++) {
    const length = 8 + (i * 7) % 60;
    const text = Array.from({ length }, (_, n) => words[(i * 3 + n) % words.length]).join(' ');
    add.run(text, `${text[0].toUpperCase()}${text.slice(1)}.`, length, length * 400, `-${i * 17} minutes`);
  }
  db.exec('COMMIT');
  db.close();
}

async function until(what, limit, check, every = 15) {
  const end = performance.now() + limit;
  for (;;) {
    const value = await check();
    if (value) return value;
    if (performance.now() > end) throw new Error(`Timed out waiting for ${what}`);
    await sleep(every);
  }
}

/** The local dictation API, reached the way any other app reaches it. */
function client(data) {
  const { port, secret } = JSON.parse(readFileSync(path.join(data, 'agent-session.json'), 'utf8'));
  const base = `http://127.0.0.1:${port}`;
  return {
    async ready() {
      const nonce = randomBytes(32).toString('hex');
      const reply = await fetch(`${base}/v1/status?nonce=${nonce}`, { signal: AbortSignal.timeout(2000) }).then((r) => r.json());
      return reply.proof === createHmac('sha256', secret).update(nonce).digest('hex');
    },
    async post(route, body = {}) {
      const reply = await fetch(`${base}/v1/dictation/${route}`, {
        method: 'POST', headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' }, body: JSON.stringify(body),
      });
      const value = await reply.json();
      if (!reply.ok) throw new Error(`${route}: ${JSON.stringify(value)}`);
      return value;
    },
  };
}

async function dictate(api, tools, root) {
  const begun = performance.now();
  const pill = tools.pillShown ? until('the pill', 5000, () => tools.pillShown(root), 5).then(() => performance.now() - begun, () => null) : null;
  const { session } = await api.post('start');
  const started = performance.now() - begun;
  let seq = 0;
  const speakUntil = performance.now() + counts['speak-ms'];
  while (performance.now() < speakUntil) {
    seq = (await api.post('status', { session, since: seq, wait_ms: Math.min(500, Math.max(1, Math.round(speakUntil - performance.now()))) })).seq;
  }
  const stopped = performance.now();
  await api.post('stop', { session });
  let reply;
  do reply = await api.post('status', { session, since: seq, wait_ms: 5000 }), seq = reply.seq;
  while (!['done', 'failed', 'cancelled'].includes(reply.state));
  if (reply.state !== 'done' || !reply.text.includes('mock provider')) throw new Error(`The dictation ended as ${JSON.stringify(reply)}`);
  return { startMs: started, pillMs: await pill, processMs: performance.now() - stopped };
}

async function launch(app, data, env, log) {
  const out = openSync(log, 'a');
  rmSync(path.join(data, 'agent-session.json'), { force: true });
  const begun = performance.now();
  const child = spawn(app, [], { env, cwd: data, stdio: ['ignore', out, out], detached: process.platform !== 'win32' });
  child.on('error', () => {});
  const alive = () => { if (child.exitCode !== null) throw new Error(`Verenu exited with ${child.exitCode}. See ${log}`); };
  return { child, begun, alive };
}

/** From then on, its number can belong to another process. */
function ended(child) { return child.exitCode !== null || child.signalCode !== null; }

async function quit(tools, running) {
  // Windows remembers from this whose processes they are.
  if (!ended(running.child)) await tools.processes(running.child.pid).catch(() => {});
  tools.quit(running.child);
  await until('Verenu to quit', 15000, () => ended(running.child), 50).catch(() => running.child.kill('SIGKILL'));
  await sleep(500);
  // Helpers that a crash left behind. macOS ends them itself.
  await tools.endRest?.();
}

const parent = args.keep ? path.resolve(args.keep) : tmpdir();
mkdirSync(parent, { recursive: true });
// Always a new folder, because on Windows it also tells which WebView2 belongs to this run.
// Windows can hand out a shortened name for the temporary folder, and other programs then report the full one.
const work = realpathSync.native(mkdtempSync(path.join(parent, 'verenu-memory-')));
const mark = randomBytes(16).toString('hex');
const tools = await platformTools(path.join(here, 'memory'), work, mark);
const provider = await startProvider();
let speaker;

function environment(home) {
  const data = path.join(home, 'data');
  return { ...process.env, ...tools.environment(home), VERENU_APP_DATA_DIR_OVERRIDE: data, VERENU_MEMORY_MARK: mark };
}

/** Lets each app make its own database once, then fills it with history. */
async function prepare(app, index) {
  const home = path.join(work, `profile-${index}`);
  const data = path.join(home, 'data');
  mkdirSync(data, { recursive: true });
  writeFileSync(path.join(data, 'settings.json'), JSON.stringify(settingsFor(provider.port)));
  await writeGrant(data);
  const running = await launch(app, data, environment(home), path.join(work, `prepare-${index}.log`));
  try {
    await until('the first start', 90000, async () => { running.alive(); return existsSync(path.join(data, 'agent-session.json')) && client(data).ready().catch(() => false); });
    await until('the first window', 60000, () => { running.alive(); return tools.mainShown(running.child.pid); }, 50);
    await sleep(3000);
  } finally {
    await quit(tools, running);
  }
  await writeHistory(data, counts.history);
  return home;
}

async function sample(root) {
  // Three looks a second apart, so one short burst does not decide the number.
  const looks = [];
  for (let i = 0; i < 3; i++) {
    if (i) await sleep(1000);
    const processes = await tools.processes(root);
    looks.push({ bytes: processes.reduce((sum, one) => sum + one.bytes, 0), processes });
  }
  return looks.sort((a, b) => a.bytes - b.bytes)[1];
}

async function measure(app, template, name) {
  const home = path.join(work, name);
  cpSync(template, home, { recursive: true });
  const data = path.join(home, 'data');
  const running = await launch(app, data, environment(home), path.join(work, `${name}.log`));
  const root = running.child.pid;
  const result = { app, states: {}, times: {}, dictations: [] };
  const take = async (state) => { running.alive(); result.states[state] = await sample(root); };
  try {
    await until('the window', 90000, () => { running.alive(); return tools.mainShown(root); });
    result.times.windowMs = performance.now() - running.begun;
    const api = await until('the local API', 30000, async () => {
      if (!existsSync(path.join(data, 'agent-session.json'))) return null;
      const api = client(data);
      return await api.ready().catch(() => false) && api;
    });
    await sleep(counts['open-ms']);
    await take('open');
    await tools.closeMain(root);
    await until('the window to close', 15000, async () => !await tools.mainShown(root), 50);
    await sleep(counts['tray-ms']);
    await take('tray');
    if (!args['skip-dictation']) {
      const before = provider.seen.transcriptions;
      for (let i = 0; i < counts.dictations; i++) {
        if (i) await sleep(1500);
        result.dictations.push(await dictate(api, tools, root));
      }
      if (provider.seen.transcriptions - before < counts.dictations) throw new Error('The mock provider was not used');
      await sleep(5000);
      await take('dictated');
      await sleep(counts['idle-ms']);
      await take('idle');
    }
    if (tools.reopen) {
      const again = performance.now();
      await tools.reopen(app, environment(home), data);
      await until('the window to come back', 30000, () => tools.mainShown(root));
      result.times.reopenMs = performance.now() - again;
    }
  } finally {
    await quit(tools, running);
  }
  if (!args.keep) rmSync(home, { recursive: true, force: true });
  return result;
}

const report = {
  metric: tools.metric, platform: `${process.platform} ${release()} ${process.arch}`, cpu: cpus()[0]?.model, totalMemory: totalmem(),
  date: new Date().toISOString(), options: { ...counts, settings: args.setting },
  apps: args.app.map((app) => ({ app: path.resolve(app), bytes: statSync(app).size, sha256: createHash('sha256').update(readFileSync(app)).digest('hex') })),
  runs: [], failures: [],
};
const save = () => args.out && writeFileSync(args.out, JSON.stringify(report, null, 1));
try {
  if (args.play) speaker = spawn(args.play, { shell: true, stdio: 'ignore', detached: process.platform !== 'win32' });
  const templates = [];
  for (const [index, { app }] of report.apps.entries()) templates.push(await prepare(app, index));
  for (let run = 0; run < counts.runs; run++) {
    // Every other round starts with the other app, so a slow drift hits both.
    const order = report.apps.map((_, index) => index);
    if (run % 2) order.reverse();
    for (const index of order) {
      try {
        const result = await measure(report.apps[index].app, templates[index], `run-${run}-${index}`);
        report.runs.push({ run, index, ...result });
        console.error(`run ${run + 1}/${counts.runs} app ${index + 1}: ${STATES.filter(({ id }) => result.states[id]).map(({ id }) => `${id} ${(result.states[id].bytes / 1048576).toFixed(1)}`).join(', ')} MiB`);
      } catch (error) {
        report.failures.push({ run, index, error: String(error?.message ?? error) });
        console.error(`run ${run + 1}/${counts.runs} app ${index + 1} failed: ${error?.message ?? error}`);
      }
      save();
    }
  }
} finally {
  provider.close();
  if (speaker?.pid && !ended(speaker)) {
    try {
      // The player runs below a shell. Windows has no group to end both with.
      if (process.platform === 'win32') { await tools.processes(speaker.pid); await tools.endRest(); }
      else process.kill(-speaker.pid);
    } catch {}
  }
  tools.dispose?.();
}
report.summary = summarize(report);
save();
console.log(table(report));
if (!args.keep) rmSync(work, { recursive: true, force: true });
process.exitCode = report.failures.length ? 1 : 0;
