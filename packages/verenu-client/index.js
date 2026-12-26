import { createHmac, randomBytes, timingSafeEqual } from 'node:crypto';
import { constants } from 'node:fs';
import fs from 'node:fs/promises';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

// Verenu cancels a recording after 15 s without a status call.
const POLL_MS = 5_000;
const LEVEL_INTERVAL_MS = 100;

export class VerenuError extends Error {
  constructor(code, message, details = {}) {
    super(message);
    this.name = 'VerenuError';
    this.code = code;
    Object.assign(this, details);
  }
}

export class Verenu {
  #name;
  #tokenFile;
  #dataDir;
  #token;

  constructor({ name, tokenFile, dataDir } = {}) {
    if (!name || !tokenFile) throw new TypeError('Verenu needs { name, tokenFile }');
    this.#name = name;
    this.#tokenFile = path.resolve(tokenFile);
    this.#dataDir = dataDir;
  }

  /** True when Verenu is open on this computer. */
  async isRunning() {
    const verenu = await findVerenu(this.#dataDir);
    verenu?.agent.destroy();
    return Boolean(verenu);
  }

  /** True when the user has approved this app and has not removed it. */
  async isConnected() {
    const token = await this.#loadToken();
    if (!token) return false;
    const { status } = await this.#call('authorization-status', () => ({ token }));
    return status === 'approved';
  }

  /** Asks the user for access. Returns at once if this app is already approved. */
  async connect({ onCode, signal } = {}) {
    if (await this.isConnected()) return;
    const token = randomBytes(32).toString('hex');
    const { code } = await this.#call('authorize', (secret) => ({
      token,
      persistent: true,
      client: { name: this.#name, kind: 'app', scopes: ['dictation'] },
      proof: hmac(secret, `authorize:${token}`),
    }));
    try {
      onCode?.(code);
      let status = 'pending';
      while (status === 'pending') {
        await sleep(500, undefined, { signal });
        ({ status } = await this.#call('authorization-status', () => ({ token })));
      }
      if (status !== 'approved') throw new VerenuError('denied', 'Access was denied or the request expired.');
      await this.#saveToken(token);
    } catch (error) {
      await this.#call('revoke', () => ({ token })).catch(() => {});
      throw error;
    }
  }

  /** Gives up access and deletes the saved token. */
  async disconnect() {
    const token = await this.#loadToken();
    if (!token) return;
    await this.#call('revoke', () => ({ token }));
    await fs.rm(this.#tokenFile, { force: true });
    this.#token = undefined;
  }

  /** Says whether a dictation could start now, without opening the microphone. */
  async ready() {
    const { ready, busy, reason } = await this.#dictation('ready');
    return { ready, busy, reason };
  }

  /** Starts recording. The returned dictation has stop(), cancel() and a text promise. */
  async start({ onState, onLevel, signal } = {}) {
    signal?.throwIfAborted();
    const { session } = await this.#dictation('start');
    const act = (action) => this.#dictation(action, { session });
    const cancel = () => act('cancel').then(() => {}, () => {});
    signal?.addEventListener('abort', cancel, { once: true });
    const text = this.#follow(session, { onState, onLevel })
      .finally(() => signal?.removeEventListener('abort', cancel));
    // The caller may only look at `text` after stop(); do not crash the process first.
    text.catch(() => {});
    if (signal?.aborted) await cancel();
    return { text, cancel, stop: async () => { await act('stop'); return text; } };
  }

  async #follow(session, { onState, onLevel }) {
    let seq;
    let state;
    for (;;) {
      const update = await this.#dictation('status', {
        session,
        since: seq,
        wait_ms: onLevel && state === 'recording' ? 0 : POLL_MS,
      });
      seq = update.seq;
      if (update.state !== state) {
        state = update.state;
        onState?.(state);
      }
      if (state === 'done') return update.text;
      if (state === 'failed' || state === 'cancelled') {
        throw new VerenuError(update.code ?? state, `Dictation ${state}${update.code ? `: ${update.code}` : ''}`);
      }
      if (onLevel && state === 'recording') {
        onLevel(update.level ?? 0);
        await sleep(LEVEL_INTERVAL_MS);
      }
    }
  }

  async #dictation(action, body = {}) {
    const token = await this.#loadToken();
    if (!token) throw new VerenuError('unauthorized', 'Not connected to Verenu. Call connect() first.');
    return this.#call(`dictation/${action}`, () => body, token);
  }

  async #call(route, makeBody, token) {
    const verenu = await findVerenu(this.#dataDir);
    if (!verenu) throw notRunning();
    try {
      return await request(verenu, 'POST', `/v1/${route}`, makeBody(verenu.secret), token);
    } finally {
      verenu.agent.destroy();
    }
  }

  async #loadToken() {
    if (this.#token) return this.#token;
    const saved = await readPrivateFile(this.#tokenFile);
    if (saved && !/^[a-f\d]{64}$/.test(saved.trim())) throw new Error(`${this.#tokenFile} is not a Verenu token file`);
    return (this.#token = saved?.trim());
  }

  async #saveToken(token) {
    await fs.mkdir(path.dirname(this.#tokenFile), { recursive: true, mode: 0o700 });
    await fs.rm(this.#tokenFile, { force: true });
    await fs.writeFile(this.#tokenFile, token, { mode: 0o600, flag: 'wx' });
    this.#token = token;
  }
}

/** Folders where Verenu may publish the port of its local API. */
function dataDirs() {
  const home = os.homedir();
  if (process.env.VERENU_APP_DATA_DIR_OVERRIDE) return [process.env.VERENU_APP_DATA_DIR_OVERRIDE];
  if (process.platform === 'win32') return [path.join(process.env.APPDATA ?? home, 'Verenu')];
  if (process.platform === 'darwin') return [path.join(home, 'Library/Application Support/Verenu')];
  const standard = path.join(home, '.config');
  return [...new Set([process.env.XDG_CONFIG_HOME || standard, standard])].map((dir) => path.join(dir, 'Verenu'));
}

const notRunning = () => new VerenuError('not_running', 'Verenu is not running.');

/**
 * Allows one connection and never opens a second. Another program can take the port as soon
 * as Verenu exits, so the token must go to the same connection that gave the proof.
 */
function singleConnection() {
  const agent = new http.Agent({ keepAlive: true, maxSockets: 1 });
  const open = agent.createConnection;
  let used = false;
  agent.createConnection = function createConnection(options, callback) {
    if (used) return void callback(notRunning());
    used = true;
    return open.call(this, options, callback);
  };
  return agent;
}

/** Finds a running Verenu and returns the connection it proved itself on. */
async function findVerenu(dataDir) {
  for (const dir of dataDir ? [dataDir] : dataDirs()) {
    const file = await readPrivateFile(path.join(dir, 'agent-session.json'));
    if (!file) continue;
    const { port, secret } = JSON.parse(file);
    // The file can outlive Verenu, and another program can then take the port.
    // Only Verenu can answer with this proof, so check it before sending a token.
    const nonce = randomBytes(32).toString('hex');
    const verenu = { port, secret, agent: singleConnection() };
    const status = await request(verenu, 'GET', `/v1/status?nonce=${nonce}`).catch(() => null);
    if (secret && isProof(status?.proof, secret, nonce)) return verenu;
    verenu.agent.destroy();
  }
  return null;
}

const hmac = (secret, message) => createHmac('sha256', secret).update(message).digest('hex');

function isProof(proof, secret, nonce) {
  const expected = hmac(secret, nonce);
  return typeof proof === 'string' && proof.length === expected.length
    && timingSafeEqual(Buffer.from(proof), Buffer.from(expected));
}

async function readPrivateFile(filename) {
  let file;
  try {
    file = await fs.open(filename, constants.O_RDONLY | (constants.O_NOFOLLOW ?? 0));
    const stat = await file.stat();
    if (process.getuid && (stat.uid !== process.getuid() || stat.mode & 0o077)) {
      throw new Error(`${filename} must be readable only by you`);
    }
    return await file.readFile('utf8');
  } catch (error) {
    if (error.code === 'ENOENT') return undefined;
    throw error;
  } finally {
    await file?.close();
  }
}

function request({ port, agent }, method, route, body, token) {
  return new Promise((resolve, reject) => {
    const payload = body && JSON.stringify(body);
    const req = http.request({
      host: '127.0.0.1',
      port,
      agent,
      method,
      path: route,
      timeout: 30_000,
      headers: {
        ...(payload && { 'content-type': 'application/json', 'content-length': Buffer.byteLength(payload) }),
        ...(token && { authorization: `Bearer ${token}` }),
      },
    }, async (res) => {
      try {
        let data = '';
        res.setEncoding('utf8');
        for await (const chunk of res) data += chunk;
        const reply = JSON.parse(data);
        if (res.statusCode === 200) resolve(reply);
        else reject(new VerenuError(reply.code ?? `http_${res.statusCode}`, reply.error ?? 'Verenu refused the request.', reply.reason && { reason: reply.reason }));
      } catch (error) {
        reject(error);
      }
    });
    req.on('timeout', () => req.destroy(new Error('Verenu did not answer in time.')));
    req.on('error', (error) => reject(error.code === 'ECONNREFUSED' ? notRunning() : error));
    req.end(payload);
  });
}
