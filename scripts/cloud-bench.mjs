#!/usr/bin/env node
// Measures what a cloud dictation sends and how long it takes on simulated links.
//
//   node scripts/cloud-bench.mjs [--link perfect,onebar,quarter] [--seconds 5,15,60] [--reps 3]
//                                [--provider groq] [--out file.json] [--label text] [--binary file]
//
// The app's own requests go to a fake service in a private network namespace, over TLS and at
// the real addresses. Nothing leaves this PC and no key is used. The speech is LibriSpeech.
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import https from 'node:https';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const CACHE = path.join(os.homedir(), '.cache/verenu/speech');
const SPEECH_URL = 'https://www.openslr.org/resources/31/dev-clean-2.tar.gz';
// Delay is one way and `limit` is the buffer in packets, as in scripts/sync-bench.mjs.
const LINKS = {
  perfect: 'delay 0.2ms',
  onebar: 'delay 150ms rate 100kbit loss 3% limit 60',
  quarter: 'delay 400ms rate 20kbit loss 10% limit 24',
};
const MODELS = { groq: 'whisper-large-v3-turbo,qwen/qwen3.8-27b', openai: 'gpt-4o-mini-transcribe,gpt-5.1' };
const HOSTS = ['api.groq.com', 'api.openai.com', 'openrouter.ai', 'api.x.ai', 'api.assemblyai.com', 'sync.assemblyai.com', 'generativelanguage.googleapis.com'];

const args = Object.fromEntries(process.argv.slice(2).join('\0').split(/(?:^|\0)--/).filter(Boolean)
  .map((part) => { const [key, ...value] = part.split('\0'); return [key, value.join(' ') || 'true']; }));
const sh = (command) => execFileSync('bash', ['-ec', command], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
const median = (values) => values.slice().sort((a, b) => a - b)[Math.floor(values.length / 2)];

function build() {
  if (args.binary) return path.resolve(args.binary);
  const result = spawnSync('node', ['scripts/cargo-jobs.mjs', 'test', '--manifest-path', 'src-tauri/Cargo.toml', '--lib', '--no-run', '--message-format=json'],
    { cwd: ROOT, encoding: 'utf8', maxBuffer: 1 << 30, stdio: ['ignore', 'pipe', 'inherit'] });
  if (result.status !== 0) throw new Error('the bench build failed');
  return result.stdout.split('\n').filter((line) => line.includes('"executable":"') && line.includes('verenu')).map((line) => JSON.parse(line)).at(-1).executable;
}

/** Forty recordings by different people, as WAV files. */
function speech() {
  const folder = path.join(CACHE, 'wav');
  if (fs.existsSync(folder) && fs.readdirSync(folder).length === 40) return folder;
  fs.mkdirSync(folder, { recursive: true });
  const all = path.join(CACHE, 'LibriSpeech/dev-clean-2');
  if (!fs.existsSync(all)) sh(`cd '${CACHE}' && curl -sSLf -o speech.tar.gz '${SPEECH_URL}' && tar xzf speech.tar.gz`);
  const files = sh(`find '${all}' -name '*.flac' | sort`).trim().split('\n');
  for (let index = 0; index < 40; index++) {
    const file = files[Math.floor((index * 37 * files.length) / 1480)];
    sh(`ffmpeg -loglevel error -y -i '${file}' -ac 1 -ar 16000 -c:a pcm_s16le '${folder}/${String(index).padStart(2, '0')}.wav'`);
  }
  return folder;
}

const RAW = 'So I was thinking, um, that we could move the meeting to Thursday afternoon, because on Wednesday I have, I have another call at the same time.';
const CLEAN = 'I was thinking that we could move the meeting to Thursday afternoon, because on Wednesday I have another call at the same time.';

/** Answers at once, so the measured time is all network. */
function serve(folder) {
  sh(`cd '${folder}'
    openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout ca.key -out ca.pem -days 2 -subj '/CN=bench root' 2>/dev/null
    openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout leaf.key -out leaf.csr -subj '/CN=${HOSTS[0]}' 2>/dev/null
    openssl x509 -req -in leaf.csr -CA ca.pem -CAkey ca.key -CAcreateserial -days 2 -out leaf.pem -extfile <(echo 'subjectAltName=${HOSTS.map((host) => `DNS:${host}`).join(',')}') 2>/dev/null`);
  const server = https.createServer({ key: fs.readFileSync(`${folder}/leaf.key`), cert: fs.readFileSync(`${folder}/leaf.pem`), keepAliveTimeout: 60_000 }, (request, response) => {
    request.on('data', () => {});
    request.on('end', () => {
      const audio = request.url.includes('transcriptions');
      const body = audio ? { text: RAW } : { choices: [{ index: 0, finish_reason: 'stop', message: { role: 'assistant', content: CLEAN } }], usage: { prompt_tokens: 1, completion_tokens: 1 } };
      // The next dictation comes much later, when the connection is long gone.
      const last = request.url.includes('chat');
      response.writeHead(200, { 'content-type': 'application/json', connection: last ? 'close' : 'keep-alive' });
      response.end(JSON.stringify(body));
    });
  });
  return new Promise((resolve) => server.listen(443, '127.0.0.1', () => resolve(server)));
}

async function inside() {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'verenu-cloud-bench-'));
  const rows = [];
  try {
    sh(`ip link set lo mtu 1280 gso_max_segs 1 gso_max_size 1280 up
      nft add table inet bench; nft add counter inet bench up; nft add counter inet bench down
      nft 'add chain inet bench out { type filter hook output priority 0; tcp dport 443 counter name up; tcp sport 443 counter name down; }'
      printf '127.0.0.1 %s\\n' localhost ${HOSTS.join(' ')} > '${folder}/hosts'; mount --bind '${folder}/hosts' /etc/hosts
      echo 'hosts: files' > '${folder}/names'; mount --bind '${folder}/names' /etc/nsswitch.conf`);
    const server = await serve(folder);
    for (const link of args.link.split(',')) {
      sh(`tc qdisc replace dev lo root netem ${LINKS[link]}`);
      const child = spawn(args.binary, ['--exact', 'api::net_bench::dictation', '--ignored', '--nocapture'], {
        stdio: ['ignore', 'pipe', 'inherit'],
        env: {
          PATH: process.env.PATH, HOME: folder, XDG_CONFIG_HOME: folder, TMPDIR: folder, LANG: 'C.UTF-8', RUST_LOG: 'warn', SSL_CERT_FILE: `${folder}/ca.pem`,
          VERENU_CLOUD_BENCH_PROVIDER: args.provider, VERENU_CLOUD_BENCH_MODELS: MODELS[args.provider], VERENU_CLOUD_BENCH_SECONDS: args.seconds,
          VERENU_CLOUD_BENCH_REPS: args.reps, VERENU_CLOUD_BENCH_SPEECH: args.speech,
        },
      });
      let text = '';
      child.stdout.on('data', (chunk) => { text += chunk; });
      await new Promise((resolve) => child.on('close', resolve));
      const results = text.split('\n').filter((line) => line.includes('RESULT ')).map((line) => JSON.parse(line.slice(line.indexOf('{'))));
      for (const seconds of args.seconds.split(',').map(Number)) {
        const some = results.filter((result) => result.seconds === seconds);
        if (some.length === 0) { console.error(text); throw new Error('no results'); }
        const middle = (key) => median(some.map((result) => result[key]));
        const row = { label: args.label ?? '', link, seconds, reps: some.length, ms: middle('ms'), heard_ms: middle('heard_ms'), clean_ms: middle('clean_ms'),
          audio_bytes: middle('audio_bytes'), clean_bytes: middle('clean_bytes'), down: middle('down'), failures: some.map((result) => result.failure).filter(Boolean) };
        rows.push(row);
        console.log(JSON.stringify(row));
      }
    }
    server.close();
    if (args.out) fs.writeFileSync(args.out, JSON.stringify(rows, null, 1));
  } finally {
    sh('umount /etc/hosts /etc/nsswitch.conf || true');
    fs.rmSync(folder, { recursive: true, force: true });
  }
}

if (args.inside) {
  await inside();
  process.exit(0);
}
const options = { link: 'perfect,onebar,quarter', seconds: '5,15,60', reps: '3', provider: 'groq', ...args, binary: build(), speech: speech() };
const child = spawn('unshare', ['-Urnmpf', '--mount-proc', '--kill-child', process.execPath, fileURLToPath(import.meta.url), '--inside',
  ...Object.entries(options).flatMap(([key, value]) => [`--${key}`, value])], { stdio: 'inherit' });
child.on('exit', (code) => process.exit(code ?? 1));
