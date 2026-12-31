#!/usr/bin/env node
// Measures the real device sync over simulated links.
//
//   node scripts/sync-bench.mjs [--link perfect,onebar,quarter,rtt] [--scenario edits,...]
//                               [--reps 10] [--history 2000] [--out file.json] [--label text]
//                               [--binary file] [--other file]   test builds for the two devices
//                                                  In `update`, both start on `--other`, the older one.
//                               [--wall udp|answers]             a firewall that stops packets
//                               [--icon file.png]                the icon in the `app` scenario
//                               [--old 0|1|2]                    which device runs `--other` in `mixed`
//                               [--break cut|restart|route]      what happens during the first sync of `big`
//                               [--retries 41] [--receipts 2352]   more records in `first` and `cut`
//
// Two devices run in separate network namespaces joined by a virtual cable. netem shapes
// the cable, so nothing here touches the PC's own network. Data directories are temporary
// and the text is a public-domain book. See docs/lan-sync.md for the scenarios.
import { spawn, spawnSync, execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { once } from 'node:events';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import readline from 'node:readline';
import { fileURLToPath } from 'node:url';
import { big, bigthree } from './sync-bench-big.mjs';
import { introduce, join as joinThree, mixed, through, words } from './sync-bench-three.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const CORPUS = {
  url: 'https://www.gutenberg.org/cache/epub/308/pg308.txt',
  file: path.join(os.homedir(), '.cache/verenu/sync-bench/pg308.txt'),
};
// Delay is one way. `limit` is the bottleneck buffer in packets, a few seconds deep as on a
// phone network.
const LINKS = {
  perfect: { netem: 'delay 0.2ms', rttMs: 0.4 },
  rtt: { netem: 'delay 500ms limit 100000', rttMs: 1000 },
  // Wide enough for everything, and slow enough to change something halfway through a first sync.
  narrow: { netem: 'delay 20ms rate 150kbit limit 200', rttMs: 40 },
  onebar: { netem: 'delay 150ms rate 100kbit loss 3% limit 60', rttMs: 300 },
  quarter: { netem: 'delay 400ms rate 20kbit loss 10% limit 24', rttMs: 800 },
};
const SCENARIOS = ['edits', 'dictation', 'app', 'idle', 'restart', 'detour', 'few', 'lot', 'first', 'cut', 'update', 'routes', 'nearby', 'limits', 'through', 'introduce', 'mixed'];
const UUIDS = ['11111111-1111-4111-8111-111111111111', 'eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee', '99999999-9999-4999-8999-999999999999'];
const ADDRESSES = ['100.64.0.1', '100.64.0.2', '100.64.0.3'];
const HOME = ['192.168.50.1', '192.168.50.2'];

const args = Object.fromEntries(process.argv.slice(2).join('\0').split(/(?:^|\0)--/).filter(Boolean)
  .map((part) => { const [key, ...value] = part.split('\0'); return [key, value.join(' ') || 'true']; }));
// Dictations come from these on both devices. Only the first device has the last one.
const APPS = { firefox: 'Firefox', code: 'Code', slack: 'Slack', 'org.gnome.evolution': 'Evolution', 'sample-studio': 'Sample Studio' };
const ONLY_ON_FIRST = 'sample-studio';
/** A `wpctl` with one speaker, which is muted while the file is there. */
const SPEAKER = `#!/bin/sh
muted="$HOME/speaker-muted"
case "$1" in
  inspect) echo 'id 40, type PipeWire:Interface:Node' ;;
  get-volume) if [ -e "$muted" ]; then echo 'Volume: 0.40 [MUTED]'; else echo 'Volume: 0.40'; fi ;;
  set-mute) if [ "$3" = 1 ]; then : > "$muted"; else rm -f "$muted"; fi ;;
esac
`;
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const sh = (command) => execFileSync('bash', ['-c', command], { encoding: 'utf8' });
const log = (text) => console.error(`[${new Date().toISOString().slice(11, 19)}] ${text}`);

function quantile(values, q) {
  const sorted = values.filter((v) => v !== null).sort((a, b) => a - b);
  return sorted.length ? sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))] : null;
}

function testBinary() {
  if (args.binary) return path.resolve(args.binary);
  const build = spawnSync('node', ['scripts/cargo-jobs.mjs', 'test', '--manifest-path', 'src-tauri/Cargo.toml', '--lib', '--no-run', '--message-format=json',
    // Compression and SQLite run at release speed. The app crate stays quick to build.
    '--config', 'profile.dev.package."*".opt-level=2'], { cwd: ROOT, encoding: 'utf8', maxBuffer: 1 << 30, stdio: ['ignore', 'pipe', 'inherit'] });
  if (build.status !== 0) throw new Error('the bench build failed');
  const line = build.stdout.split('\n').filter((text) => text.includes('"executable":"') && text.includes('verenu')).map((text) => JSON.parse(text)).at(-1);
  return line.executable;
}

async function corpus() {
  if (!fs.existsSync(CORPUS.file)) {
    const response = await fetch(CORPUS.url);
    if (!response.ok) throw new Error(`could not download the bench text: ${response.status}`);
    fs.mkdirSync(path.dirname(CORPUS.file), { recursive: true });
    const text = await response.text();
    const body = text.slice(text.indexOf('*** START'), text.indexOf('*** END'));
    fs.writeFileSync(CORPUS.file, body.slice(body.indexOf('\n')));
  }
  log(`text ${createHash('sha256').update(fs.readFileSync(CORPUS.file)).digest('hex').slice(0, 12)}`);
  return CORPUS.file;
}

class Device {
  constructor(index, enter) {
    this.index = index;
    this.enter = enter;
    this.next = 1;
    this.waiting = new Map();
  }

  async start(binary, text, directory, seed) {
    this.directory = directory;
    fs.mkdirSync(directory, { recursive: true });
    this.exited = false;
    this.starting = [binary, text, directory, seed];
    const applications = path.join(directory, '.local/share/applications');
    fs.mkdirSync(applications, { recursive: true });
    for (const [id, name] of Object.entries(APPS)) {
      if (id === ONLY_ON_FIRST && this.index) continue;
      const icon = path.resolve(args.icon ?? path.join(ROOT, 'src-tauri/icons/128x128.png'));
      fs.writeFileSync(path.join(applications, `${id}.desktop`), `[Desktop Entry]\nType=Application\nName=${name}\nExec=${id}\nIcon=${icon}\n`);
    }
    fs.writeFileSync(path.join(directory, 'user-dirs.dirs'), 'XDG_DOWNLOAD_DIR="$HOME/Downloads"\n');
    // Without a speaker there is nothing to mute.
    const tools = path.join(directory, 'bin');
    fs.mkdirSync(tools, { recursive: true });
    fs.writeFileSync(path.join(tools, 'wpctl'), SPEAKER, { mode: 0o755 });
    const pipe = path.join(directory, 'replies');
    fs.rmSync(pipe, { force: true });
    execFileSync('mkfifo', [pipe]);
    const [command, ...prefix] = [...this.enter, binary, '--exact', 'sync::bench::device', '--ignored', '--nocapture'];
    this.process = spawn(command, prefix, {
      stdio: ['pipe', fs.openSync(path.join(directory, 'log'), 'a'), fs.openSync(path.join(directory, 'log'), 'a')],
      env: {
        PATH: `${tools}:${process.env.PATH}`, HOME: directory, XDG_CONFIG_HOME: directory, XDG_RUNTIME_DIR: directory, TMPDIR: directory,
        LANG: 'C.UTF-8', GDK_BACKEND: 'x11', DISPLAY: process.env.DISPLAY, NO_AT_BRIDGE: '1', RUST_LOG: args.log ?? 'warn',
        VERENU_APP_DATA_DIR_OVERRIDE: path.join(directory, 'data'), VERENU_SYNC_BENCH_UUID: UUIDS[this.index], VERENU_SYNC_BENCH_SEED: String(seed * 10 + this.index + 1),
        // The app limits itself to two of these on Linux when it starts.
        MALLOC_ARENA_MAX: '2',
        VERENU_SYNC_BENCH_CORPUS: text, VERENU_SYNC_BENCH_OUT: pipe, ...(args.trace ? { TRACE: '1' } : {}),
      },
    });
    this.process.on('exit', (code) => { this.exited = true; for (const { reject } of this.waiting.values()) reject(new Error(`device ${this.index} exited with ${code}; see ${directory}/log`)); });
    this.process.stdin.on('error', () => {});
    const ready = new Promise((resolve, reject) => this.waiting.set('ready', { resolve, reject }));
    readline.createInterface({ input: fs.createReadStream(pipe) }).on('line', (line) => {
      const reply = JSON.parse(line);
      const id = reply.ready ? 'ready' : reply.id;
      this.waiting.get(id)?.resolve(reply);
      this.waiting.delete(id);
    });
    await ready;
    Object.assign(this, await this.send('info'));
  }

  send(cmd, more = {}) {
    if (this.exited) return Promise.reject(new Error(`device ${this.index} is gone`));
    const id = this.next++;
    return new Promise((resolve, reject) => {
      this.waiting.set(id, { resolve, reject });
      this.process.stdin.write(`${JSON.stringify({ id, cmd, ...more })}\n`);
    });
  }

  /** What the Sync page says while it is open. Older builds have no such page. */
  page(open) { return this.has_page ? this.send('page', { open }) : null; }

  async query(sql) { return (await this.send('query', { sql })).value; }

  /** Bytes and packets this device has put on the link, headers included. */
  sent(name = 'sent') {
    const [command, ...prefix] = [...this.enter, 'nft', '-j', 'list', 'counters'];
    const counter = JSON.parse(execFileSync(command, prefix, { encoding: 'utf8' })).nftables.find((entry) => entry.counter?.name === name).counter;
    return { bytes: counter.bytes, packets: counter.packets };
  }

  async stop() {
    if (!this.exited) { this.process.stdin.write('{"cmd":"quit"}\n'); await sleep(200); }
    if (!this.exited) this.process.kill('SIGKILL');
  }

  /** Ends the app without a goodbye, as a crash or a dead battery would. */
  async crash() {
    const gone = once(this.process, 'exit');
    this.process.kill('SIGKILL');
    await gone;
  }

  again() { return this.start(...this.starting); }
}

class Lab {
  constructor(binary, text) { this.binaries = [binary, args.other ? path.resolve(args.other) : binary]; this.text = text; this.rows = []; }

  prepareNetwork() {
    this.peer = spawn('unshare', ['-n', 'sleep', 'infinity'], { stdio: 'ignore' });
    const pid = this.peer.pid;
    for (let attempt = 0; ; attempt++) {
      const own = fs.readlinkSync('/proc/self/ns/net');
      try { if (fs.readlinkSync(`/proc/${pid}/ns/net`) !== own) break; } catch { /* not started yet */ }
      if (attempt > 200) throw new Error('the second namespace did not start');
      sh('sleep 0.01');
    }
    this.enter = [[], ['nsenter', '-t', String(pid), '-n']];
    const setup = (index) => `
      ip link set lo up; ip addr add ${ADDRESSES[index]}/24 dev link${index}
      ip link set link${index} mtu 1280 gso_max_segs 1 gso_max_size 1280 up
      sysctl -qw net.ipv4.tcp_congestion_control=cubic net.ipv6.conf.all.disable_ipv6=1
      nft add table inet bench; nft add counter inet bench sent
      nft 'add chain inet bench out { type filter hook output priority 0; oifname "link${index}" counter name sent; }'
      ${this.firewall(index)}`;
    sh(`ip link add link0 type veth peer name link1 netns ${pid}`);
    sh(setup(0));
    execFileSync('nsenter', ['-t', String(pid), '-n', 'bash', '-c', setup(1)]);
  }

  /** `--wall udp` drops every UDP packet. `--wall answers` lets only answers in to the first device. */
  firewall(index) {
    if (args.wall === 'udp') return "nft 'add chain inet bench in { type filter hook input priority 0; meta l4proto udp drop; }'";
    if (args.wall === 'answers' && index === 0) return "nft 'add chain inet bench in { type filter hook input priority 0; meta l4proto udp ct state new drop; }'";
    return '';
  }

  shape(netem) {
    [0, 1].forEach((index) => {
      const [command, ...prefix] = [...this.enter[index], 'tc', 'qdisc', 'replace', 'dev', `link${index}`, 'root', 'netem', ...netem.split(' ')];
      execFileSync(command, prefix);
    });
  }

  cut() { this.shape('loss 100%'); }
  restore() { this.shape(LINKS[this.link].netem); }

  async devices(seed, { contexts = 8, terms = 300, history = 200, peerHistory = 40, retries = 0, receipts = 0 } = {}) {
    this.root = fs.mkdtempSync(path.join(os.tmpdir(), 'verenu-sync-bench-'));
    this.pair = [0, 1].map((index) => new Device(index, this.enter[index]));
    await Promise.all(this.pair.map((device, index) => device.start(this.binaries[index], this.text, path.join(this.root, String(index)), seed)));
    await this.pair[0].send('seed', { contexts, terms, dictations: history, retries, receipts });
    await this.pair[1].send('seed', { contexts: 0, terms: 0, dictations: peerHistory });
  }

  /** Pairs the way a person does it: details from one device, code typed on the other. */
  async connect() {
    const [a, b] = this.pair;
    await b.page(true);
    const { code } = await a.send('pair', { details: `verenu-sync://${b.uuid}@${ADDRESSES[1]}:${b.port}` });
    const accepted = await b.send('accept', { code });
    await b.page(false);
    if (accepted.error) throw new Error(accepted.error);
    return accepted.at;
  }

  async settledPair(seed, sizes) {
    this.shape(LINKS.perfect.netem);
    await this.devices(seed, sizes);
    await this.connect();
    await this.converge(120_000);
    await sleep(3000);
  }

  async converge(limit) {
    const started = Date.now();
    for (;;) {
      // Slow links leave the cleanup cache out on purpose.
      const digests = await Promise.all(this.pair.map(async (device) => { const { cache, ...rest } = (await device.send('digest')).digest; return JSON.stringify(rest); }));
      if (digests.every((digest) => digest === digests[0])) return true;
      if (Date.now() - started > limit) { log(`not equal: ${digests.join(' ')}`); return false; }
      await sleep(500);
    }
  }

  async teardown() {
    const used = await Promise.all(this.pair.map(async (device) => (await device.send('status')).limits).map((asked) => asked.catch(() => null)));
    if (used.some(Boolean)) this.record({ scenario: 'limits used at most, in percent', used });
    await Promise.all(this.pair.map((device) => device.stop()));
    if (args.keep) log(`kept ${this.root}`); else fs.rmSync(this.root, { recursive: true, force: true });
  }

  usage(cmd) { return Promise.all(this.pair.map((device) => device.send(cmd))); }

  counters() { return this.pair.map((device) => device.sent()); }

  /** Waits until the link has been silent for `quiet` ms, for at most `limit` ms. */
  async quiet(quiet, limit) {
    const started = Date.now();
    let last = JSON.stringify(this.counters());
    let since = Date.now();
    while (Date.now() - since < quiet && Date.now() - started < limit) {
      await sleep(100);
      const now = JSON.stringify(this.counters());
      if (now !== last) { last = now; since = Date.now(); }
    }
  }

  traffic(before, after = this.counters()) {
    return { up: after[0].bytes - before[0].bytes, down: after[1].bytes - before[1].bytes, packets: after[0].packets + after[1].packets - before[0].packets - before[1].packets };
  }

  record(row) {
    const full = { label: args.label ?? '', link: this.link, ...row };
    this.rows.push(full);
    // The rest is still measured, but a run that lost or missed something must not look fine.
    if (full.failed || full.equal === false || full.missed) process.exitCode = 1;
    log(JSON.stringify(full));
    if (args.out) fs.writeFileSync(args.out, JSON.stringify(this.rows, null, 1));
  }

  /** One change at a time on either device, timed from its commit to its arrival. */
  async changes(kinds, reps) {
    const limit = 300_000;
    for (const kind of kinds) {
      const samples = [];
      for (let rep = 0; rep < reps; rep++) {
        const [from, to] = rep % 2 ? [1, 0] : [0, 1];
        // `--quick` only collects times: it does not wait for silence to count bytes.
        if (args.quick) await sleep(LINKS[this.link].rttMs * 1.5); else await this.quiet(2500, 45_000);
        await sleep(Math.random() * (args.quick ? 300 : 1500));
        const before = this.counters();
        const value = `${kind} ${rep} ${'sample draft notes review planning'.split(' ')[rep % 5]}`;
        let change;
        let sql;
        if (kind === 'rename') { change = this.pair[from].send('rename', { name: value }); sql = 'SELECT EXISTS(SELECT 1 FROM contexts WHERE name=?1)'; }
        if (kind === 'word') { change = this.pair[from].send('word', { term: value }); sql = 'SELECT EXISTS(SELECT 1 FROM dictionary d JOIN dictionary_contexts c ON c.dictionary_id=d.id WHERE d.term=?1)'; }
        if (kind === 'dictation') { change = this.pair[from].send('dictate'); sql = 'SELECT EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1)'; }
        const made = await change;
        const seen = await this.pair[to].send('wait', { sql, value: made.uuid ?? value, timeout_ms: limit });
        if (!args.quick) await this.quiet(4000, 60_000);
        const moved = this.traffic(before);
        const [out, back] = from ? [moved.down, moved.up] : [moved.up, moved.down];
        samples.push({ ms: seen.at ? (seen.at - made.at) / 1000 : null, out, back, packets: moved.packets });
      }
      const of = (key, q) => quantile(samples.map((sample) => sample[key]), q);
      this.record({ scenario: kind, reps, ms: of('ms', 0.5), p90: of('ms', 0.9), out: of('out', 0.5), back: of('back', 0.5), total: quantile(samples.map((s) => s.out + s.back), 0.5), packets: of('packets', 0.5), missed: samples.filter((s) => s.ms === null).length,
        samples: args.samples ? samples.map((sample) => [Math.round(sample.ms), sample.out + sample.back]) : undefined,
        rtts: this.link === 'rtt' ? of('ms', 0.5) / LINKS.rtt.rttMs : undefined });
    }
  }

  /** An app only the first device has: its first dictation there, the name and icon that
      follow, and the next dictations. An older second device never asks. */
  async app(asks) {
    const [a, b] = this.pair;
    for (const step of ['first dictation from an unknown app', 'second', 'third']) {
      await this.quiet(2500, 45_000);
      const before = this.counters();
      const { at, uuid } = await a.send('dictate', { app: ONLY_ON_FIRST });
      const seen = await b.send('wait', { sql: 'SELECT EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1)', value: uuid, timeout_ms: 300_000 });
      const known = asks ? await b.send('app', { app: ONLY_ON_FIRST, timeout_ms: 300_000 }) : {};
      await this.quiet(4000, 60_000);
      const moved = this.traffic(before);
      this.record({ scenario: 'app', step, ms: seen.at ? (seen.at - at) / 1000 : null, name_ms: known.at ? (known.at - at) / 1000 : undefined, name: known.name, icon: known.icon, out: moved.up, back: moved.down, total: moved.up + moved.down, packets: moved.packets, missed: seen.at && (!asks || known.name) ? 0 : 1 });
    }
  }

  /** Lets both ends learn how slow the link has become, as they would have on a real one. */
  async warm(link) {
    for (let turn = 0; turn < 12; turn++) { await Promise.all(this.pair.map((device) => device.send('dictate'))); await sleep(LINKS[link].rttMs * 1.3); }
    await this.converge(120_000);
    await this.quiet(3000, 45_000);
  }

  async idle(seconds) {
    await this.quiet(5000, 45_000);
    const before = this.counters();
    const started = Date.now();
    await sleep(seconds * 1000);
    const moved = this.traffic(before);
    const scale = 3600_000 / (Date.now() - started);
    this.record({ scenario: 'idle', seconds, total: Math.round((moved.up + moved.down) * scale), out: Math.round(moved.up * scale), back: Math.round(moved.down * scale), packets: Math.round(moved.packets * scale) });
  }

  /** Every mix of "silence the others" and "let the others silence this one", spoken on each device in
      turn. An older second device has a single setting for both. */
  async muting() {
    this.shape(LINKS[this.link].netem);
    await this.devices(Number(args.seed ?? 1), { contexts: 1, terms: 1, history: 1, peerHistory: 1 });
    const names = ['first', args.other ? 'older second' : 'second'];
    const record = (step, ok, more = {}) => this.record({ scenario: 'muting', step, missed: ok ? 0 : 1, ...more });
    const state = (index) => this.pair[index].send('muting');
    const until = async (index, wanted, limit = 5000) => {
      const started = Date.now();
      for (;;) {
        const seen = await state(index);
        if (wanted(seen)) return { ms: Date.now() - started, seen };
        if (Date.now() - started > limit) return { ms: null, seen };
        await sleep(25);
      }
    };
    // The first versions with this had one setting for both, and pairing turned nothing on.
    let older = false;
    const choose = async (index, asks, allows) => {
      await this.pair[index].send('set', { key: 'sync_muting_enabled', value: asks });
      if (!(older && index)) await this.pair[index].send('set', { key: 'sync_mute_allowed', value: allows });
    };

    await this.connect();
    older = !!args.other && (await until(1, ({ allows }) => allows === true, 2000)).ms === null;
    for (const index of older ? [0] : [0, 1]) {
      const { ms, seen } = await until(index, ({ asks, allows }) => asks === true && allows === true);
      record(`a new pair turns both on, ${names[index]} device`, ms !== null, seen);
    }

    for (const [firstAsks, firstAllows, secondAsks, secondAllows] of Array.from({ length: 16 }, (_, bits) => [1, 2, 4, 8].map((bit) => !!(bits & bit)))) {
      if (older && secondAsks !== secondAllows) continue;
      await choose(0, firstAsks, firstAllows);
      await choose(1, secondAsks, secondAllows);
      for (const [from, asks, allows] of [[0, firstAsks, secondAllows], [1, secondAsks, firstAllows]]) {
        const to = 1 - from;
        await this.pair[from].send('speak', { on: true });
        let ok;
        let ms;
        if (asks && allows) {
          let seen;
          ({ ms, seen } = await until(to, ({ muted }) => muted));
          // The answer is there as soon as the mute is, and nobody may show an old refusal.
          ok = ms !== null && (older && to === 1 || seen.pauses) && (older && from === 1 || (await until(from, ({ refused }) => refused === false)).ms !== null);
        } else {
          const told = !asks || (older && from === 1) || (await until(from, ({ refused }) => refused === true)).ms !== null;
          await sleep(400);
          ok = told && !(await state(to)).muted;
        }
        ok &&= !(await state(from)).muted;
        await this.pair[from].send('speak', { on: false });
        const released = await until(to, ({ muted }) => !muted);
        record(`${names[from]} speaks, asks: ${asks}, the other allows: ${allows}`, ok && released.ms !== null, { muted_ms: ms, released_ms: ms === undefined ? undefined : released.ms });
      }
    }

    await choose(0, true, true);
    await choose(1, true, true);
    // A click on the pill of the first device, while the second one speaks.
    const speak = (on) => this.pair[1].send('speak', { on });
    const stays = async (wanted, ms) => {
      for (const started = Date.now(); Date.now() - started < ms; await sleep(25)) if (!wanted(await state(0))) return false;
      return true;
    };
    await speak(true);
    const named = await until(0, ({ by }) => !!by);
    record('the muted device says who asked', named.ms !== null && named.seen.muted, { ms: named.ms });
    await this.pair[0].send('unmute');
    const clicked = await until(0, ({ muted, by }) => !muted && !by, 300);
    record('a click unmutes at once', clicked.ms !== null, { ms: clicked.ms });
    // Several heartbeats, and longer than the lease of a mute.
    record('it stays unmuted for the rest of the dictation', await stays(({ muted, by }) => !muted && !by, 9000));
    if (!older) record('the click does not look like a refusal', (await state(1)).refused === false);
    this.cut();
    await sleep(9000);
    this.restore();
    record('also after the connection broke and came back', await stays(({ muted, by }) => !muted && !by, 12000));
    await speak(false);
    await sleep(500);
    await speak(true);
    const next = await until(0, ({ muted, by }) => muted && !!by);
    record('the next dictation mutes again', next.ms !== null, { ms: next.ms });
    await speak(false);
    await until(0, ({ muted, by }) => !muted && !by);

    await this.pair[0].send('set', { key: 'sync_pause_media', value: false });
    await this.pair[1].send('speak', { on: true });
    const onlyMuted = await until(0, (seen) => seen.muted);
    record('a device that only mutes does not pause', onlyMuted.ms !== null && !onlyMuted.seen.pauses);
    await this.pair[1].send('speak', { on: false });
    await until(0, (seen) => !seen.muted);
    await this.pair[0].send('speak', { on: true });
    const muted = await until(1, (seen) => seen.muted);
    await choose(1, false, false);
    const freed = await until(1, (seen) => !seen.muted);
    record('taking the permission back during a dictation ends the mute', muted.ms !== null && freed.ms !== null, { ms: freed.ms });
    await this.pair[0].send('speak', { on: false });

    await choose(0, false, false);
    await this.pair[1].page(true);
    const { code, error } = await this.pair[0].send('pair again', { uuid: this.pair[1].uuid });
    const again = error ? { error } : await this.pair[1].send('accept', { code });
    await this.pair[1].page(false);
    await sleep(500);
    const kept = await Promise.all([state(0), state(1)]);
    record('pairing the same device again keeps the choice', !again.error && kept.every(({ asks, allows }) => asks !== true && allows !== true), { error: again.error, kept });

    if (await this.pair[0].query('SELECT COUNT(*) FROM sync_peers') !== 1) record('still paired', false);
    await this.pair[0].send('unpair', { uuid: this.pair[1].uuid });
    await sleep(500);
    await this.connect();
    const fresh = await until(0, ({ asks, allows, refused }) => asks === true && allows === true && refused === false);
    record('a removed device counts as new', fresh.ms !== null, fresh.seen);
  }

  /** The signal disappears, one device keeps working, then the signal returns. */
  async offline(name, { dictations, words, seconds }, limit) {
    const [a, b] = this.pair;
    this.cut();
    await sleep(2000);
    if (dictations > 1) await a.send('dictate', { count: dictations - 1 });
    for (let index = 0; index < words; index++) await a.send('word', { term: `${name} ${this.link} ${index}` });
    const { uuid } = await a.send('dictate');
    await sleep(seconds * 1000);
    const total = await a.query('SELECT COUNT(*) FROM transcriptions');
    const before = this.counters();
    this.restore();
    const restored = Date.now() * 1000;
    const newest = b.send('wait', { sql: 'SELECT EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1)', value: uuid, timeout_ms: limit });
    const seen = await newest;
    const everything = await b.send('wait', { sql: `SELECT COUNT(*)>=${total} FROM transcriptions WHERE ?1=?1`, value: '', timeout_ms: Math.max(1000, Math.round(limit - (Date.now() - restored / 1000))) });
    const equal = everything.at ? await this.converge(60_000) : false;
    await this.quiet(4000, 60_000);
    const moved = this.traffic(before);
    this.record({ scenario: name, dictations, words, missed: seen.at ? 0 : 1, newest_ms: seen.at ? (seen.at - restored) / 1000 : null, ms: everything.at ? (everything.at - restored) / 1000 : null, out: moved.up, back: moved.down, total: moved.up + moved.down, packets: moved.packets, equal,
      arrived: await b.query('SELECT COUNT(*) FROM transcriptions'), expected: total });
  }

  /** The signal goes and comes back. Then packets stop getting through although connections
      still would, and then nothing does. */
  async detour() {
    const [a, b] = this.pair;
    const rename = async (name) => {
      const { at } = await a.send('rename', { name });
      const seen = await b.send('wait', { sql: 'SELECT EXISTS(SELECT 1 FROM contexts WHERE name=?1)', value: name, timeout_ms: 60_000 });
      return seen.at ? (seen.at - at) / 1000 : null;
    };
    const now = async () => { const started = Date.now(); const { error } = await a.send('sync'); return { ms: Date.now() - started, error }; };
    this.record({ scenario: 'sync now', ...await now() });
    this.cut();
    this.record({ scenario: 'sync now without signal', ...await now() });
    this.restore();
    this.record({ scenario: 'signal back', ms: await rename('Detour zero') });
    this.enter.forEach((enter) => { const [command, ...prefix] = [...enter, 'bash', '-c', "nft 'add chain inet bench late { type filter hook input priority 1; meta l4proto udp drop; }'"]; execFileSync(command, prefix); });
    this.record({ scenario: 'packets blocked', ms: await rename('Detour one') });
    this.record({ scenario: 'then', ms: await rename('Detour two') });
    this.record({ scenario: 'sync now', ...await now() });
    this.cut();
    this.record({ scenario: 'sync now without signal', ...await now() });
    this.restore();
    this.record({ scenario: 'signal back', ms: await rename('Detour three') });
  }

  /** The second device is closed without a goodbye, the first keeps working, then the
      second starts again. `ms` counts from the moment its app is ready. */
  async restart(name, { dictations, words, seconds }, limit) {
    const [a, b] = this.pair;
    await this.quiet(4000, 60_000);
    await b.crash();
    for (let index = 0; index < words; index++) await a.send('word', { term: `${name} ${this.link} ${index}` });
    if (dictations > 1) await a.send('dictate', { count: dictations - 1 });
    const { uuid } = await a.send('dictate');
    await sleep(seconds * 1000);
    const before = this.counters();
    await b.again();
    const started = Date.now();
    const seen = await b.send('wait', { sql: 'SELECT EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1)', value: uuid, timeout_ms: limit });
    const equal = seen.at ? await this.converge(60_000) : false;
    await this.quiet(4000, 60_000);
    const moved = this.traffic(before);
    this.record({ scenario: name, dictations, words, ms: seen.at ? seen.at / 1000 - started : null, out: moved.up, back: moved.down, total: moved.up + moved.down, packets: moved.packets, equal });
  }

  /** Pairs with a big history already there. `cut` drops the signal halfway through. */
  async first(name, history, limit, cut) {
    this.shape(LINKS[this.link].netem);
    await this.devices(Number(args.seed ?? 1), { history, retries: Number(args.retries ?? 0), receipts: Number(args.receipts ?? 0) });
    const records = '(SELECT COUNT(*) FROM transcriptions)+(SELECT COUNT(*) FROM api_calls)+(SELECT COUNT(*) FROM transcription_receipts)';
    // Both devices end with everything from both.
    const want = (await Promise.all(this.pair.map((device) => device.query(`SELECT ${records}`)))).reduce((sum, rows) => sum + rows);
    const start = await this.usage('measure');
    const before = this.counters();
    let started;
    for (let attempt = 1; ; attempt++) {
      try { started = await this.connect(); break; } catch (error) {
        log(`pairing attempt ${attempt} failed: ${error.message}`);
        if (attempt === 5) { this.record({ scenario: name, history, failed: error.message }); return; }
        await sleep(3000);
      }
    }
    const [a, b] = this.pair;
    const count = (rows, ms) => b.send('wait', { sql: `SELECT ${records}>=${rows} WHERE ?1=?1`, value: '', timeout_ms: ms });
    const remaining = () => Math.max(1000, Math.round(limit - (Date.now() - started / 1000)));
    const newest = b.send('wait', { sql: 'SELECT ?1 IN (SELECT uuid FROM transcriptions)', value: await a.query('SELECT uuid FROM transcriptions ORDER BY created_at DESC LIMIT 1'), timeout_ms: limit });
    let lost = 0;
    if (cut) {
      const half = await count(Math.floor(want / 2), limit);
      if (half.at) {
        this.cut();
        await sleep(20_000);
        this.restore();
        lost = 20_000;
      }
    }
    const done = await count(want, remaining());
    // Comparing the devices takes memory of its own.
    const peak = await this.usage('usage');
    const equal = done.at ? await this.converge(120_000) : false;
    await this.quiet(4000, 60_000);
    const moved = this.traffic(before);
    const end = await this.usage('usage');
    this.record({ scenario: name, history, newest_ms: done.at ? ((await newest).at - started) / 1000 : null, ms: done.at ? (done.at - started) / 1000 - lost : null, out: moved.up, back: moved.down, total: moved.up + moved.down, packets: moved.packets, equal,
      arrived: await b.query(`SELECT ${records}`), expected: want, devices: end.map((now, index) => ({ written: now.written - start[index].written, cpu_ms: now.cpu_ms - start[index].cpu_ms, memory_kb: start[index].memory_kb, peak_kb: peak[index].peak_kb, database: now.database })), status: done.at ? undefined : (await a.send('status')).peers });
  }

  /** Both devices pair on the older build and update one after the other. Then the first one's
      key cannot be read for a while, and after that it is gone. Nobody may lose their pair,
      except where the key is gone, and then pairing again must keep all data. */
  async update() {
    const newer = this.binaries[0];
    this.binaries = [this.binaries[1], this.binaries[1]];
    await this.settledPair(Number(args.seed ?? 1), { history: 60, peerHistory: 20, terms: 40 });
    const [a, b] = this.pair;
    let turn = 0;
    const both = async (step) => {
      const samples = [];
      for (const [from, to] of [[a, b], [b, a]]) {
        const { at, uuid } = await from.send('dictate');
        const seen = await to.send('wait', { sql: 'SELECT EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1)', value: uuid, timeout_ms: 60_000 });
        samples.push(seen.at ? Math.round((seen.at - at) / 1000) : null);
      }
      turn += 1;
      const equal = await this.converge(30_000);
      this.record({ scenario: 'update', turn, step, ms: samples, missed: samples.filter((ms) => ms === null).length, equal, pairs: await Promise.all([a, b].map((device) => device.query('SELECT COUNT(*) FROM sync_peers'))) });
    };
    const expect = async (device, step, wanted, limit = 40_000) => {
      const started = Date.now();
      let status;
      do { status = await device.send('status'); if (wanted(status)) break; await sleep(250); } while (Date.now() - started < limit);
      const ok = wanted(status);
      this.record({ scenario: 'update', step, ms: Date.now() - started, problem: status.problem, peer: status.peers[0]?.state, reason: status.peers[0]?.reason, missed: ok ? 0 : 1, error: ok ? undefined : status.peers[0]?.error });
    };
    const restart = async (device, change = () => {}) => {
      await device.stop();
      change(path.join(device.directory, 'data', 'sync-identity.key'));
      await device.again();
    };
    await both('both on the older build');
    a.starting[0] = newer;
    await restart(a);
    await both('first device updated');
    b.starting[0] = newer;
    await restart(b);
    await both('both updated');

    // A folder in its place: something is there, and it cannot be read.
    await restart(a, (key) => { fs.renameSync(key, `${key}.aside`); fs.mkdirSync(key); });
    await expect(a, 'key cannot be read', ({ problem }) => problem === 'key_unreadable', 5000);
    await b.send('sync');
    await expect(b, 'meanwhile, seen from the other device', ({ peers: [peer] }) => peer.state === 'offline' && peer.reason === 'not_open');
    const key = path.join(a.directory, 'data', 'sync-identity.key');
    fs.rmdirSync(key);
    fs.renameSync(`${key}.aside`, key);
    await expect(a, 'key readable again, nobody did anything', ({ problem }) => problem === null);
    await both('the pair is still there');

    const before = await Promise.all([a, b].map((device) => device.query('SELECT COUNT(*) FROM transcriptions')));
    await restart(a, (file) => fs.rmSync(file));
    await expect(a, 'key is gone', ({ problem, peers: [peer] }) => problem === 'key_missing' && peer.reason === 'key_missing', 5000);
    await b.page(true);
    const start = await a.send('pair again', { uuid: b.uuid });
    await expect(b, 'the other device notices the new key', ({ peers: [peer] }) => peer.reason === 'key_changed');
    const accepted = start.error ? start : await b.send('accept', { code: start.code });
    this.record({ scenario: 'update', step: 'paired again', failed: accepted.error });
    await both('after pairing again');
    this.record({ scenario: 'update', step: 'nothing was lost', missed: (await Promise.all([a, b].map((device) => device.query('SELECT COUNT(*) FROM transcriptions')))).some((count, index) => count < before[index] + 2) ? 1 : 0 });

    // Asleep: the cable is there and nothing answers. Closed: the device answers for itself.
    this.cut();
    await a.send('sync');
    await expect(a, 'the other device is silent', ({ peers: [peer] }) => peer.state === 'offline');
    this.shape(LINKS.perfect.netem);
    await both('signal back');
  }

  inside(index, command) {
    const [program, ...prefix] = [...this.enter[index], 'bash', '-c', command];
    execFileSync(program, prefix);
  }

  /** Two devices pair over Tailscale. Then both are at home as well, leave, and come back.
      Discovery is blocked, so all they can know about home is what they tell each other. */
  async routes() {
    this.shape('delay 20ms');
    await this.devices(Number(args.seed ?? 1), { history: 60, peerHistory: 20, terms: 40 });
    await this.connect();
    await this.converge(60_000);
    await sleep(5000);
    const step = async (name, wanted, change) => {
      const before = this.counters();
      const started = Date.now();
      change();
      const routes = async () => (await Promise.all(this.pair.map((device) => device.send('status')))).map(({ peers: [peer] }) => peer.route);
      // With an older build on one side, the data only has to arrive.
      const there = (found) => !!args.other || found.every((route) => route === wanted);
      let found = await routes();
      while (!there(found) && Date.now() - started < 30_000) { await sleep(100); found = await routes(); }
      const ms = Date.now() - started;
      await this.quiet(5000, 30_000);
      const { up, down, packets } = this.traffic(before);
      const arrival = [];
      for (const [from, to] of [this.pair, [...this.pair].reverse()]) {
        const { at, uuid } = await from.send('dictate');
        const seen = await to.send('wait', { sql: 'SELECT EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1)', value: uuid, timeout_ms: 60_000 });
        arrival.push(seen.at ? Math.round((seen.at - at) / 1000) : null);
      }
      this.record({ scenario: 'routes', step: name, found, ms, bytes: up + down, packets, arrival, missed: arrival.filter((time) => time === null).length + (there(found) ? 0 : 1) });
    };
    await step('paired over Tailscale', 'tailscale', () => {});
    await step('both at home', 'lan', () => {
      sh(`ip link add eth0 type veth peer name eth0 netns ${this.peer.pid}`);
      [0, 1].forEach((index) => this.inside(index, `nft add rule inet bench out oifname eth0 counter name sent
        nft 'add chain inet bench home { type filter hook input priority 0; udp dport 5353 drop; }'
        ip addr add ${HOME[index]}/24 dev eth0; ip link set eth0 up`));
    });
    await step('one leaves', 'tailscale', () => this.inside(1, 'ip addr flush dev eth0'));
    await step('back home', 'lan', () => this.inside(1, `ip addr add ${HOME[1]}/24 dev eth0`));
    await step('the network at home breaks unnoticed', 'tailscale', () => {
      [0, 1].forEach((index) => this.inside(index, 'tc qdisc replace dev eth0 root netem loss 100%'));
      this.pair[0].send('word', { term: 'Lighthouse' });
    });
    this.record({ scenario: 'routes', step: 'end', equal: await this.converge(30_000) });
    sh('ip link del eth0');
    this.shape(LINKS.perfect.netem);
  }

  /** Two devices on the same Wi-Fi. What a stranger there sees is written to a file and searched.
      Then both get new addresses at once, with multicast DNS blocked. */
  async nearby() {
    sh(`ip link add eth0 type veth peer name eth0 netns ${this.peer.pid}`);
    const home = (last) => [0, 1].forEach((index) => this.inside(index, `ip addr flush dev eth0; ip addr add 192.168.50.${last + index}/24 dev eth0; ip link set eth0 up; ip route replace default dev eth0`));
    [0, 1].forEach((index) => this.inside(index, 'nft add rule inet bench out oifname eth0 counter name sent'));
    home(1);
    this.shape('loss 100%');
    await this.devices(Number(args.seed ?? 1), { history: 60, peerHistory: 20, terms: 40 });
    const [a, b] = this.pair;
    const record = (step, ok, more = {}) => this.record({ scenario: 'nearby', step, missed: ok ? 0 : 1, ...more });
    const until = async (wanted, limit) => { const started = Date.now(); while (Date.now() - started < limit) { if (await wanted()) return Date.now() - started; await sleep(100); } return null; };
    const sees = async (device) => (await device.send('status')).nearby > 0;
    const file = path.join(this.root, 'seen.pcap');
    const listen = async () => { const process = spawn('tcpdump', ['-Z', 'root', '-i', 'eth0', '-U', '-w', file, 'not arp and not icmp'], { stdio: 'ignore' }); await sleep(1000); if (process.exitCode !== null) throw new Error('tcpdump did not start'); return process; };
    /** Whether anything on the network said who is there, and to whom packets went. */
    const heard = async (process) => {
      await sleep(300);
      process.kill('SIGINT');
      await once(process, 'exit');
      const bytes = fs.readFileSync(file);
      const told = [a.uuid, b.uuid, a.name, b.name, '100.64.0.'].filter((secret) => bytes.includes(secret)).length;
      const lines = execFileSync('tcpdump', ['-Z', 'root', '-nr', file], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).split('\n').filter(Boolean);
      return { told, packets: lines.length, everyone: lines.filter((line) => line.includes('239.255.86.82')).length, mdns: lines.filter((line) => line.includes('224.0.0.251')).length };
    };

    let ear = await listen();
    await sleep(10_000);
    let network = await heard(ear);
    record('no pair, no page: silent', network.packets === 0 || (!!args.other && !network.told), network);
    await this.shape('delay 1ms');
    await a.send('pair', { details: `verenu-sync://${b.uuid}@${ADDRESSES[1]}:${b.port}` });
    let pairing;
    await until(async () => { pairing = (await a.send('status')).pairing; return pairing?.error; }, 10_000);
    record('refused by address while the page is closed', !!pairing?.error?.includes('Open Settings > Sync') && !(await a.query('SELECT COUNT(*) FROM sync_peers')), { error: pairing?.error });
    this.shape('loss 100%');

    // The first device's page stays open until they are paired. It does not look around without.
    await a.page(true);
    const watching = setInterval(() => a.page(true), 10_000);
    ear = await listen();
    await b.page(true);
    const seen = await until(() => sees(a), 15_000);
    network = await heard(ear);
    record('visible with the page open', seen !== null && network.told > 0, { ms: seen, ...network });
    await b.page(false);
    const gone = await until(async () => !await sees(a), 15_000);
    record('gone when it closes', gone !== null, { ms: gone });
    await b.page(true);
    const back = await until(() => sees(a), 15_000);
    const forgotten = await until(async () => !await sees(a), 45_000);
    record('gone when the page crashes', back !== null && forgotten > 20_000 && forgotten < 35_000, { ms: forgotten });

    await b.page(true);
    await until(() => sees(a), 15_000);
    const { code } = await a.send('pair', { nearby: b.uuid });
    await until(async () => (await b.send('status')).pairing?.phase === 'awaiting_code', 10_000);
    await b.page(false);
    await sleep(35_000);
    const accepted = await b.send('accept', { code });
    record('a code on the screen survives leaving the page', !accepted.error && await this.converge(60_000), { error: accepted.error });

    clearInterval(watching);
    await a.page(false);
    [0, 1].forEach((index) => this.inside(index, "nft 'add chain inet bench home { type filter hook input priority 0; udp dport 5353 drop; }'"));
    await sleep(5000);
    ear = await listen();
    await sleep(60_000);
    record('an idle minute, both pages closed', !(network = await heard(ear)).told, network);
    const both = async (step) => {
      ear = await listen();
      const before = this.counters();
      home(step === 'both moved' ? 11 : 21);
      const started = Date.now();
      const arrival = [];
      for (const [from, to] of [[a, b], [b, a]]) {
        const { uuid } = await from.send('dictate');
        const seen = await to.send('wait', { sql: 'SELECT EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1)', value: uuid, timeout_ms: 60_000 });
        arrival.push(seen.at ? Date.now() - started : null);
      }
      const { up, down } = this.traffic(before);
      const network = await heard(ear);
      record(step, !arrival.includes(null) && !network.told, { arrival, bytes: up + down, ...network });
    };
    await both('both moved');
    await sleep(3000);
    await both('both moved again');

    // As after an update of both devices from a version that noted no addresses.
    await Promise.all(this.pair.map((device) => device.crash()));
    this.pair.forEach((device) => {
      const data = path.join(device.directory, 'data');
      const files = fs.readdirSync(data, { recursive: true }).map((file) => path.join(data, file));
      for (const file of files.filter((file) => file.endsWith('settings.json'))) {
        const settings = JSON.parse(fs.readFileSync(file, 'utf8'));
        delete settings.sync_discovered_routes;
        fs.writeFileSync(file, JSON.stringify(settings));
      }
      const db = files.find((file) => file.endsWith('.db'));
      execFileSync('sqlite3', [db, 'DELETE FROM sync_lines']);
    });
    ear = await listen();
    const restarted = Date.now();
    await Promise.all(this.pair.map((device) => device.again()));
    const { uuid } = await b.send('dictate');
    const found = await a.send('wait', { sql: 'SELECT EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1)', value: uuid, timeout_ms: 60_000 });
    network = await heard(ear);
    record('found without any address', !!found.at && !network.told, { ms: found.at ? Date.now() - restarted : null, ...network });
    record('end', await this.converge(30_000));
    sh('ip link del eth0');
    this.shape(LINKS.perfect.netem);
  }

  /** A stranger floods one device with connections and packets while a pair syncs. Then somebody
      guesses codes. The pair has to stay as quick as before, and to stay a pair. */
  async limits() {
    await this.settledPair(Number(args.seed ?? 1), { history: 60, peerHistory: 20, terms: 40 });
    const [a, b] = this.pair;
    sh('ip addr add 100.64.0.9/24 dev link0');
    const record = (step, ok, more = {}) => this.record({ scenario: 'limits', step, missed: ok ? 0 : 1, ...more });
    const dictate = async () => {
      const times = [];
      for (let turn = 0; turn < 10; turn++) {
        const [from, to] = turn % 2 ? [a, b] : [b, a];
        const { at, uuid } = await from.send('dictate');
        const seen = await to.send('wait', { sql: 'SELECT EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1)', value: uuid, timeout_ms: 20_000 });
        times.push(seen.at ? Math.round((seen.at - at) / 1000) : null);
        await sleep(700);
      }
      return times;
    };
    const usage = () => b.send('usage');
    const calm = await dictate();
    const before = await usage();
    let opened = 0;
    let refused = 0;
    const sockets = new Set();
    const open = () => {
      if (sockets.size >= 200) return;
      const socket = net.connect({ host: ADDRESSES[1], port: b.port, localAddress: '100.64.0.9' });
      sockets.add(socket);
      opened += 1;
      socket.on('error', () => {});
      socket.on('close', () => { sockets.delete(socket); refused += 1; });
    };
    const knocking = setInterval(() => { for (let count = 0; count < 5; count++) open(); }, 10);
    const { createSocket } = await import('node:dgram');
    const udp = createSocket('udp4');
    await new Promise((resolve) => udp.bind(0, '100.64.0.9', resolve));
    const junk = setInterval(() => { for (let count = 0; count < 20; count++) { const packet = Buffer.alloc(120, count); packet[0] = count % 2 ? 0xc0 : 7; udp.send(packet, b.port, ADDRESSES[1]); } }, 10);
    const flooded = await dictate();
    clearInterval(knocking);
    clearInterval(junk);
    udp.close();
    const after = await usage();
    for (const socket of sockets) socket.destroy();
    record('flooded by a stranger', !flooded.includes(null), { calm, flooded, opened, refused, memory_kb: [before.memory_kb, after.memory_kb], cpu_ms: after.cpu_ms - before.cpu_ms });

    const pairs = () => Promise.all([a, b].map((device) => device.query('SELECT COUNT(*) FROM sync_peers')));
    const answers = [];
    for (let guess = 1; guess <= 7; guess++) {
      await b.page(true);
      // It forgets its own count, as an attacker would.
      if (guess === 6) { await a.stop(); await a.again(); await sleep(1500); }
      const start = await a.send('pair again', { uuid: b.uuid });
      if (start.error) { answers.push(start.error); continue; }
      let phase;
      for (let wait = 0; wait < 60; wait++) {
        phase = (await a.send('status')).pairing;
        if ((await b.send('status')).pairing?.phase === 'awaiting_code' || phase?.error) break;
        await sleep(100);
      }
      answers.push(phase?.error ?? (await b.send('accept', { code: start.code === '000000' ? '000001' : '000000' })).error);
      await sleep(300);
    }
    await b.page(false);
    record('five wrong codes, then no more', answers.slice(0, 5).every((answer) => answer && !answer.includes('Too many')) && answers.slice(5).every((answer) => answer?.includes('Too many wrong codes')), { answers });
    record('still a pair', !(await dictate()).includes(null) && (await pairs()).every((count) => count === 1) && await this.converge(20_000));
  }

  async run(link, scenarios) {
    this.link = link;
    if (scenarios.includes('muting')) { await this.muting(); await this.teardown(); scenarios = scenarios.filter((name) => name !== 'muting'); }
    const reps = Number(args.reps ?? 10);
    const history = Number(args.history ?? 2000);
    const limit = Number(args.limit ?? 1200) * 1000;
    const steady = scenarios.filter((name) => !['first', 'cut', 'update', 'routes', 'nearby', 'limits', 'through', 'introduce', 'mixed', 'words', 'big', 'bigthree'].includes(name));
    if (steady.length) {
      await this.settledPair(Number(args.seed ?? 1), {});
      this.shape(LINKS[link].netem);
      await sleep(2000);
      if (LINKS[link].rttMs > 1) await this.warm(link);
      if (steady.includes('edits')) await this.changes(['rename', 'word'], reps);
      if (steady.includes('dictation')) await this.changes(['dictation'], reps);
      if (steady.includes('app')) await this.app(!args.other);
      if (steady.includes('idle')) await this.idle(Number(args.idle ?? 300));
      if (steady.includes('restart')) await this.restart('restart', { dictations: 3, words: 2, seconds: Number(args.offline ?? 20) }, limit);
      if (steady.includes('detour')) await this.detour();
      if (steady.includes('few')) await this.offline('few', { dictations: 3, words: 2, seconds: Number(args.offline ?? 45) }, limit);
      if (steady.includes('lot')) await this.offline('lot', { dictations: Number(args.lot ?? 500), words: 20, seconds: Number(args.offline ?? 45) }, limit);
      this.shape(LINKS.perfect.netem);
      if (!await this.converge(180_000)) this.record({ scenario: 'converge', failed: 'the devices hold different data' });
      await this.teardown();
    }
    if (scenarios.includes('first')) { await this.first('first', history, limit, false); await this.teardown(); }
    if (scenarios.includes('update')) { await this.update(); await this.teardown(); }
    if (scenarios.includes('routes')) { await this.routes(); await this.teardown(); }
    if (scenarios.includes('nearby')) { await this.nearby(); await this.teardown(); }
    if (scenarios.includes('limits')) { await this.limits(); await this.teardown(); }
    for (const three of [through, introduce, mixed, words]) {
      if (scenarios.includes(three.name)) { await three(this, { Device, ADDRESSES, args, history, sleep, sh }); await this.teardown(); }
    }
    if (scenarios.includes('big')) { await big(this, { ADDRESSES, args, history, sleep, sh, LINKS }); await this.teardown(); }
    if (scenarios.includes('bigthree')) { await bigthree(this, { Device, ADDRESSES, args, history, sleep, sh }, joinThree); await this.teardown(); }
    if (scenarios.includes('cut')) { await this.first('cut', history, limit, true); await this.teardown(); }
  }
}

async function startScreen() {
  for (let attempt = 1; ; attempt++) {
    const screen = spawn('Xvfb', ['-displayfd', '1', '-nolock', '-nolisten', 'tcp', '-screen', '0', '64x64x24'], { stdio: ['ignore', 'pipe', 'pipe'] });
    let problem = '';
    screen.stderr.on('data', (text) => { problem = String(text).trim() || problem; });
    const number = await Promise.race([once(screen.stdout, 'data').then(([text]) => String(text).trim()), once(screen, 'exit').then(() => null)]);
    if (number !== null) { process.env.DISPLAY = `:${number}`; return screen; }
    log(`Xvfb did not start: ${problem}`);
    if (attempt === 5) throw new Error('no virtual screen');
    await sleep(500);
  }
}

if (!process.env.VERENU_SYNC_BENCH_INSIDE) {
  const binary = testBinary();
  const text = await corpus();
  const child = spawn('unshare', ['-Urnpf', '--mount-proc', '--kill-child', process.execPath, fileURLToPath(import.meta.url), ...process.argv.slice(2)],
    { stdio: 'inherit', env: { ...process.env, VERENU_SYNC_BENCH_INSIDE: '1', VERENU_SYNC_BENCH_BINARY: binary, VERENU_SYNC_BENCH_TEXT: text } });
  child.on('exit', (code) => { process.exitCode = code ?? 1; });
} else {
  // Everything started here lives in this PID namespace, so it ends with this process.
  const lab = new Lab(process.env.VERENU_SYNC_BENCH_BINARY, process.env.VERENU_SYNC_BENCH_TEXT);
  // Without a private socket folder, two runs at once can end up on the same screen, because
  // neither sees the other's processes. The first to finish would then take the other down.
  sh('mkdir -p /tmp/.X11-unix && mount -t tmpfs tmpfs /tmp/.X11-unix');
  const screen = await startScreen();
  try {
    lab.prepareNetwork();
    const links = (args.link ?? 'perfect,rtt,onebar,quarter').split(',');
    const scenarios = (args.scenario ?? SCENARIOS.join(',')).split(',');
    for (const link of links) await lab.run(link, scenarios);
    console.log(JSON.stringify(lab.rows, null, 1));
  } catch (error) {
    console.error(error);
    process.exitCode = 1;
    for (const device of lab.pair ?? []) if (!device.exited) device.process?.kill('SIGKILL');
  } finally {
    screen.kill();
    lab.peer?.kill();
  }
  process.exit();
}
