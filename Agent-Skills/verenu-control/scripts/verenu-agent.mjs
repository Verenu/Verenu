#!/usr/bin/env node
import fs from 'node:fs/promises';
import { constants } from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createInterface } from 'node:readline/promises';
import { createHmac, randomBytes } from 'node:crypto';

const skillRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const harnesses = [
  { id: 'codex', config: '.codex', skills: '.agents/skills' },
  { id: 'claude', config: '.claude', skills: '.claude/skills' },
  { id: 'cursor', config: '.cursor', skills: '.cursor/skills' },
  { id: 'grok', config: '.grok', skills: '.grok/skills' },
  { id: 'opencode', config: '.config/opencode', skills: '.config/opencode/skills' },
];
const exists = async (name) => fs.stat(name).then(() => true, () => false);

async function verifyPrivateDirectory(directory) {
  if (process.platform === 'win32') return;
  const real = await fs.realpath(directory);
  const own = process.getuid();
  let current = real;
  while (true) {
    const stat = await fs.stat(current);
    const isParent = current !== real;
    if (!stat.isDirectory() || (stat.uid !== own && stat.uid !== 0) ||
        (!isParent && (stat.uid !== own || (stat.mode & 0o077))) ||
        (isParent && (stat.mode & 0o022) && !(stat.uid === 0 && (stat.mode & 0o1000)))) {
      throw new Error('Agent grant directory and its ancestors must be trusted');
    }
    const parent = path.dirname(current);
    if (parent === current) break;
    current = parent;
  }
}

export async function detectedHarnesses(home = os.homedir()) {
  const rows = await Promise.all(harnesses.map(async (h) => ({ ...h, detected: await exists(path.join(home, h.config)), destination: path.join(home, h.skills, 'verenu-control') })));
  return rows.filter((h) => h.detected);
}

export async function installSkill(selected, { home = os.homedir(), permanent = false, replace = false } = {}) {
  if (!permanent) throw new Error('Permanent installation requires explicit consent');
  const detected = await detectedHarnesses(home);
  if (!selected.length || new Set(selected).size !== selected.length) throw new Error('Choose one or more distinct detected harnesses');
  const destinations = selected.map((id) => {
    const harness = detected.find((h) => h.id === id);
    if (!harness) throw new Error(`Harness not detected: ${id}`);
    return harness.destination;
  });
  // Preflight the entire selection before writing any harness.
  const source = await fs.realpath(skillRoot);
  const copies = [];
  for (const destination of destinations) {
    const stat = await fs.lstat(destination).catch((error) => { if (error.code !== 'ENOENT') throw error; });
    if (stat?.isSymbolicLink()) throw new Error('Refusing to replace a linked skill');
    if (stat && await fs.realpath(destination) === source) continue;
    if (stat && !replace) throw new Error('Skill already exists; inspect it and use --replace to update');
    copies.push(destination);
  }
  for (const destination of copies) {
    await fs.mkdir(path.dirname(destination), { recursive: true });
    await fs.cp(skillRoot, destination, { recursive: true, force: replace, errorOnExist: !replace });
  }
  return destinations;
}

// A saved skill keeps one long-term grant per harness, so later sessions reuse it.
export async function savedGrantFile(env = process.env) {
  const home = env.HOME || os.homedir();
  const source = await fs.realpath(skillRoot);
  for (const { id, skills } of harnesses) {
    const installed = await fs.realpath(path.join(home, skills, 'verenu-control')).catch(() => null);
    if (installed === source) return path.join(home, '.verenu-agent-state', 'agent-grants', `${id}.json`);
  }
  return null;
}

async function withGrantFile(env) {
  if (env.VERENU_AGENT_GRANT_FILE || env.VERENU_AGENT_TOKEN || env.VERENU_AGENT_PORT) return env;
  const saved = await savedGrantFile(env);
  return saved && await exists(saved) ? { ...env, VERENU_AGENT_GRANT_FILE: saved } : env;
}

function sessionPaths(env) {
  if (env.VERENU_APP_DATA_DIR_OVERRIDE) return [path.join(env.VERENU_APP_DATA_DIR_OVERRIDE, 'agent-session.json')];
  const home = env.HOME || os.homedir();
  if (process.platform === 'win32') return [path.join(env.APPDATA || '.', 'Verenu', 'agent-session.json')];
  if (process.platform === 'darwin') return [path.join(home, 'Library/Application Support/Verenu/agent-session.json')];
  const standard = path.join(home, '.config');
  return [...new Set([env.XDG_CONFIG_HOME || standard, standard].map((base) => path.join(base, 'Verenu', 'agent-session.json')))];
}

async function readDescriptor(filename) {
  let file;
  try {
    file = await fs.open(filename, constants.O_RDONLY | (constants.O_NOFOLLOW ?? 0));
    const stat = await file.stat();
    if (!stat.isFile() || stat.size > 4096 || (process.getuid && (stat.uid !== process.getuid() || (stat.mode & 0o077)))) throw new Error('The agent session file is not private to this user.');
    const value = JSON.parse(await file.readFile('utf8'));
    if (value?.version !== 1 || !/^[a-f\d-]{36}$/i.test(value.instance ?? '') || !Number.isInteger(value.port) || value.port < 1 || value.port > 65535) throw new Error('Invalid Verenu agent session file.');
    return value;
  } catch (error) {
    if (error.code === 'ENOENT') return null;
    throw error;
  } finally { await file?.close(); }
}

const hmac = (secret, message) => createHmac('sha256', secret).update(message).digest('hex');

function request(agent, port, route, { token, body, timeout = 5000 } = {}) {
  return new Promise((resolve, reject) => {
    const payload = body && JSON.stringify(body);
    const req = http.request({
      host: '127.0.0.1', port, agent, path: `/v1/${route}`, method: payload ? 'POST' : 'GET', signal: AbortSignal.timeout(timeout),
      headers: { ...(payload && { 'content-type': 'application/json', 'content-length': Buffer.byteLength(payload) }), ...(token && { authorization: `Bearer ${token}` }) },
    }, async (res) => {
      try {
        let text = '';
        res.setEncoding('utf8');
        for await (const chunk of res) text += chunk;
        resolve({ ok: res.statusCode === 200, status: res.statusCode, text });
      } catch (error) { reject(error); }
    });
    req.on('error', reject);
    req.end(payload);
  });
}

/** Allows one connection and never opens a second, so a request cannot reach a different program
 * than the one that gave the proof. */
function singleConnection() {
  const agent = new http.Agent({ keepAlive: true, maxSockets: 1 });
  const open = agent.createConnection;
  let used = false;
  agent.createConnection = function createConnection(options, callback) {
    if (used) return void callback(new Error('Verenu closed the connection. Try again.'));
    used = true;
    return open.call(this, options, callback);
  };
  return agent;
}

async function isVerenu(agent, session) {
  const nonce = randomBytes(32).toString('hex');
  const response = await request(agent, session.port, `status?nonce=${nonce}`);
  const status = JSON.parse(response.text);
  return response.ok && status.version === 1 && status.instance === session.instance && status.proof === hmac(session.secret, nonce);
}

/** Sends one request. A session from the descriptor has to prove itself on the same connection
 * first. An environment grant names its port and has no descriptor. */
async function send(session, route, options) {
  const agent = singleConnection();
  try {
    if (session.secret && !await isVerenu(agent, session)) throw new Error('Verenu restarted. Try again.');
    return await request(agent, session.port, route, options);
  } finally { agent.destroy(); }
}

/** The Verenu profiles that run now. The port and instance are public, and another program can
 * take the port after Verenu exits, so a server only counts if it knows the session's secret. */
async function liveSessions(env) {
  const live = [];
  for (const filename of sessionPaths(env)) {
    const session = await readDescriptor(filename);
    if (!session?.secret) continue;
    const agent = singleConnection();
    try {
      if (await isVerenu(agent, session)) live.push({ port: session.port, instance: session.instance, secret: session.secret, profile: await fs.realpath(path.dirname(filename)) });
    } catch { /* A stale descriptor is not a running profile. */ } finally { agent.destroy(); }
  }
  return live;
}

async function resolveSession(env) {
  const live = await liveSessions(env);
  if (live.length > 1) throw new Error('More than one Verenu profile is running. Specify VERENU_APP_DATA_DIR_OVERRIDE before connecting.');
  if (!live.length) throw new Error('No running Verenu agent session found. Open Verenu, update it if it is an older version, and try again.');
  return live[0];
}

async function verifyInstance(env, port, instance) {
  const session = (await liveSessions(env)).find((live) => live.port === port && live.instance === instance);
  if (!session) throw new Error('Verenu restarted; request a new agent grant.');
  return session;
}

async function grant(baseEnv = process.env) {
  const env = await withGrantFile(baseEnv);
  if (env.VERENU_AGENT_TOKEN || env.VERENU_AGENT_PORT) return { token: env.VERENU_AGENT_TOKEN, port: Number(env.VERENU_AGENT_PORT) };
  if (!env.VERENU_AGENT_GRANT_FILE) throw new Error('No agent grant. Set VERENU_AGENT_GRANT_FILE to a private session path and run connect, or run connect --long-term from a saved skill.');
  await verifyPrivateDirectory(path.dirname(env.VERENU_AGENT_GRANT_FILE));
  const file = await fs.open(env.VERENU_AGENT_GRANT_FILE, constants.O_RDONLY | (constants.O_NOFOLLOW ?? 0));
  try {
    const stat = await file.stat();
    if (!stat.isFile() || stat.size > 1024 || (process.platform !== 'win32' && ((stat.mode & 0o077) || stat.uid !== process.getuid()))) throw new Error('Agent grant file must be a private regular file');
    const value = JSON.parse(await file.readFile('utf8'));
    if (!/^[a-f\d-]{36}$/i.test(value.instance ?? '')) throw new Error('Invalid agent grant instance');
    if (value.persistent === true) {
      const session = await resolveSession(env);
      if (typeof value.profile !== 'string' || value.profile !== session.profile) throw new Error('This long-term grant belongs to a different Verenu profile');
      return { ...value, ...session };
    }
    return { ...value, ...await verifyInstance(env, value.port, value.instance) };
  } finally { await file.close(); }
}

const validGrant = ({ token, port }) => /^[a-f\d]{64}$/i.test(token ?? '') && Number.isInteger(port) && port >= 1 && port <= 65535;

async function authorizationRequest(session, endpoint, body) {
  if (!validGrant({ ...session, token: body.token })) throw new Error('Invalid agent grant');
  const response = await send(session, endpoint, { body });
  body = JSON.parse(response.text);
  if (!response.ok) throw new Error(body.error || `Agent API HTTP ${response.status}`);
  return body;
}

export async function connect(baseEnv = process.env, { persistent = false } = {}) {
  let env = baseEnv;
  if (persistent && process.platform === 'win32') throw new Error('Long-term grants require private file permissions and are not yet supported on Windows');
  if (env.VERENU_AGENT_TOKEN || env.VERENU_AGENT_PORT) throw new Error('Unset the environment grant before requesting an approval grant');
  if (persistent && !env.VERENU_AGENT_GRANT_FILE) {
    const saved = await savedGrantFile(env);
    if (saved) {
      env = { ...env, VERENU_AGENT_GRANT_FILE: saved };
      if (await exists(saved)) {
        const { token, ...session } = await grant(env);
        const result = await authorizationRequest(session, 'authorization-status', { token });
        if (result.status === 'denied_or_expired') throw new Error('Saved access was denied, expired, or revoked. Ask the user before requesting it again, then run disconnect followed by connect --long-term.');
        return result;
      }
      await fs.mkdir(path.dirname(saved), { recursive: true, mode: 0o700 });
    }
  }
  if (!env.VERENU_AGENT_GRANT_FILE) throw new Error('Set VERENU_AGENT_GRANT_FILE to a private session path first');
  if (!path.isAbsolute(env.VERENU_AGENT_GRANT_FILE)) throw new Error('Agent grant file path must be absolute');
  await verifyPrivateDirectory(path.dirname(env.VERENU_AGENT_GRANT_FILE));
  const parent = await fs.stat(path.dirname(env.VERENU_AGENT_GRANT_FILE));
  if (!parent.isDirectory() || (process.platform !== 'win32' && ((parent.mode & 0o077) || parent.uid !== process.getuid()))) throw new Error('Agent grant directory must be private and owned by this user');
  const { port, instance, profile } = await resolveSession(env);
  const token = randomBytes(32).toString('hex');
  const file = await fs.open(env.VERENU_AGENT_GRANT_FILE, 'wx', 0o600);
  let submitted = false;
  try {
    const stat = await file.stat();
    if (process.platform !== 'win32' && (!stat.isFile() || stat.uid !== process.getuid() || (stat.mode & 0o077) || stat.nlink !== 1)) throw new Error('Agent grant file must be private');
    await file.writeFile(JSON.stringify({ token, port, instance, persistent, ...(persistent ? { profile } : {}) }));
    await file.sync();
    if (persistent) {
      const directory = await fs.open(path.dirname(env.VERENU_AGENT_GRANT_FILE), 'r');
      try { await directory.sync(); } finally { await directory.close(); }
    }
    const session = await verifyInstance(env, port, instance);
    submitted = true;
    const result = await authorizationRequest(session, 'authorize', { token, ...(persistent && { persistent }), proof: hmac(session.secret, `authorize:${token}`) });
    await verifyInstance(env, port, instance);
    return result;
  } catch (error) {
    if (persistent && submitted) throw new Error('Authorization outcome is uncertain. Keep the private grant file and check status before retrying or disconnecting.', { cause: error });
    await fs.unlink(env.VERENU_AGENT_GRANT_FILE).catch(() => {});
    throw error;
  } finally { await file.close(); }
}

export async function invoke(command, args = {}, env = process.env) {
  const { token, ...session } = await grant(env);
  if (!validGrant({ token, port: session.port })) {
    throw new Error('Set VERENU_AGENT_TOKEN and VERENU_AGENT_PORT to the grant used to launch Verenu. This process must inherit the same grant; a separate terminal does not share its environment. See --help.');
  }
  const response = await send(session, 'invoke', { token, body: { command, args }, timeout: 65000 });
  let result;
  try { result = JSON.parse(response.text); } catch {
    if (!response.ok) throw new Error(`Agent API HTTP ${response.status}`);
    throw new Error('Agent API returned invalid JSON');
  }
  if (!response.ok) throw new Error(`Agent API HTTP ${response.status}: ${typeof result?.error === 'string' ? result.error : 'Request failed'}`);
  if (!result || typeof result !== 'object' || result.version !== 1 || !Object.hasOwn(result, 'result')) throw new Error('Unsupported agent API response');
  return result.result;
}

async function main(argv) {
  const [command, ...args] = argv;
  if (!command || command === '--help') {
    console.log(`Verenu agent CLI (Node 20+). The desktop app must be running.
Usage: node verenu-agent.mjs <command> '[JSON args]'
       node verenu-agent.mjs <command> --stdin
       node verenu-agent.mjs connect [--long-term] | status | disconnect
       node verenu-agent.mjs harnesses
       node verenu-agent.mjs install-skill
       node verenu-agent.mjs install-skill --permanent --harness codex,claude [--replace]

Use describe for the live API and supported settings. All responses are JSON.
Set VERENU_AGENT_GRANT_FILE to a new file in a private session directory, run connect,
and give the user the returned code to compare with the prompt in Verenu. After
approval, run status. Use the same grant-file path for every command. Access lasts
one hour or until revoked; disconnect revokes and deletes the grant file.
Use connect --long-term only after the user agrees to it. It remains valid across
restarts until revoked, and its grant file must stay in a private directory.
When this skill is saved in a harness, connect --long-term needs no grant-file
path. The grant is stored per harness and every later command finds it. Long-term
access is not available on Windows.
Never print or share the grant-file contents.

For scripted launches, a shared environment grant is also supported:
Linux/macOS (same shell for app and CLI):
  export VERENU_AGENT_TOKEN="$(node -e 'process.stdout.write(require("crypto").randomBytes(32).toString("hex"))')"
  export VERENU_AGENT_PORT=17421
  verenu
PowerShell:
  $env:VERENU_AGENT_TOKEN = [Convert]::ToHexString([Security.Cryptography.RandomNumberGenerator]::GetBytes(32))
  $env:VERENU_AGENT_PORT = '17421'
  & 'C:\\path\\to\\verenu.exe'

The CLI or agent must inherit these same variables; launching Verenu in a separate terminal does not grant access to an existing agent session.
Restart without these variables to revoke access. Existing app instances must be closed normally first.
Installation writes only selected detected harnesses. It does not enable the API or change global instructions.
Text history requires include_text:true on each history.page request. Output may be private.`);
    return;
  }
  if (command === 'connect') {
    if (args.some((arg) => arg !== '--long-term') || args.length > 1) throw new Error('Unknown connect option');
    console.log(JSON.stringify(await connect(process.env, { persistent: args.includes('--long-term') }), null, 2)); return;
  }
  if (command === 'status' || command === 'disconnect') {
    if (process.env.VERENU_AGENT_TOKEN || process.env.VERENU_AGENT_PORT) {
      throw new Error('Status and disconnect require an approval grant file. Revoke environment grants from Settings > Privacy or restart Verenu without the environment grant.');
    }
    const { token, ...session } = await grant();
    const result = await authorizationRequest(session, command === 'status' ? 'authorization-status' : 'revoke', { token });
    if (command === 'disconnect') await fs.unlink((await withGrantFile(process.env)).VERENU_AGENT_GRANT_FILE);
    console.log(JSON.stringify(result, null, 2)); return;
  }
  if (command === 'harnesses') { console.log(JSON.stringify(await detectedHarnesses(), null, 2)); return; }
  if (command === 'install-skill') {
    const detected = await detectedHarnesses();
    if (!detected.length) throw new Error('No supported harness configuration directories detected; use this skill from its current location');
    let selected;
    const permanent = args.includes('--permanent');
    if (permanent) {
      if (args.some((v, i) => v !== '--permanent' && v !== '--replace' && v !== '--harness' && args[i - 1] !== '--harness')) throw new Error('Unknown installation option');
      const index = args.indexOf('--harness');
      selected = index < 0 ? [] : (args[index + 1] ?? '').split(',').filter(Boolean);
    } else {
      if (args.length) throw new Error('Use --permanent with --harness for noninteractive installation');
      if (!process.stdin.isTTY) throw new Error('Interactive installation needs a terminal; explicitly choose --permanent --harness <ids> for scripts');
      const rl = createInterface({ input: process.stdin, output: process.stdout });
      try {
        console.log('Detected: ' + detected.map((h) => `${h.id} (${h.destination})`).join(', '));
        if (!/^y(es)?$/i.test((await rl.question('Install the Verenu skill permanently? [y/N] ')).trim())) return;
        selected = (await rl.question('Choose harness IDs, separated by commas (blank cancels): ')).split(',').map((s) => s.trim()).filter(Boolean);
        if (!selected.length) return;
      } finally { rl.close(); }
    }
    console.log(JSON.stringify({ installed: await installSkill(selected, { permanent: true, replace: args.includes('--replace') }) }, null, 2));
    return;
  }
  let input = '{}';
  if (args.length === 1 && args[0] === '--stdin') {
    input = '';
    for await (const chunk of process.stdin) {
      input += chunk;
      if (Buffer.byteLength(input) > 60000) throw new Error('Arguments exceed 60000 bytes');
    }
  } else if (args.length > 1) throw new Error('Expected one JSON argument or --stdin');
  else if (args.length === 1) input = args[0];
  console.log(JSON.stringify(await invoke(command, JSON.parse(input)), null, 2));
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main(process.argv.slice(2)).catch((error) => { console.error(error.message); process.exitCode = 1; });
}
