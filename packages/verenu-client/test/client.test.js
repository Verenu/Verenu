import assert from 'node:assert/strict';
import { createHmac } from 'node:crypto';
import fs from 'node:fs/promises';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { after, beforeEach, test } from 'node:test';
import { Verenu } from '../index.js';

// A stand-in for Verenu that follows docs/DICTATION_API.md.
const instance = '11111111-1111-4111-8111-111111111111';
const secret = 'ab'.repeat(32);
let grants, answer, session, starts, seen, requests, exitsAfterProof;
const routes = {
  authorize: ({ token, client, proof }) => {
    if (proof !== createHmac('sha256', secret).update(`authorize:${token}`).digest('hex')) return [403, { error: 'No proof', code: 'forbidden' }];
    grants.set(token, answer); seen = client;
    return { code: 'A1B2C3D4E5F6', expires_in_seconds: 120 };
  },
  'authorization-status': ({ token }) => ({ status: grants.get(token) ?? 'denied_or_expired' }),
  revoke: ({ token }) => { grants.delete(token); return { revoked: true }; },
  'dictation/ready': () => ({ version: 1, ready: true, busy: Boolean(session) }),
  'dictation/start': () => {
    if (session) return [409, { error: 'Verenu is already recording.', code: 'busy' }];
    starts += 1;
    session = { seq: 1, state: 'recording', level: 0.5 };
    return { session: 's1', state: 'recording', max_seconds: 600 };
  },
  'dictation/status': async ({ since, wait_ms = 0 }) => {
    for (const end = Date.now() + wait_ms; session?.seq === since && Date.now() < end;) await new Promise((r) => setTimeout(r, 5));
    return session;
  },
  'dictation/stop': () => { finish({ state: 'done', text: 'Hello, world.' }); return { state: 'processing' }; },
  'dictation/cancel': () => { finish({ state: 'cancelled', code: 'cancelled_by_app' }); return session; },
};
const finish = (result) => { session = { seq: session.seq + 1, ...result }; };

const server = http.createServer(async (req, res) => {
  const send = (status, body) => res.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(body));
  requests.push(req.url);
  const url = new URL(req.url, 'http://localhost');
  if (url.pathname === '/v1/status') {
    if (exitsAfterProof) res.setHeader('connection', 'close');
    return send(200, { version: 1, instance, proof: createHmac('sha256', secret).update(url.searchParams.get('nonce')).digest('hex') });
  }
  let body = '';
  for await (const chunk of req) body += chunk;
  const route = req.url.slice('/v1/'.length);
  if (route.startsWith('dictation/') && grants.get(req.headers.authorization?.slice(7)) !== 'approved') {
    return send(401, { error: 'Unauthorized', code: 'unauthorized' });
  }
  const reply = await routes[route](JSON.parse(body));
  return Array.isArray(reply) ? send(...reply) : send(200, reply);
});
await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
const root = await fs.mkdtemp(path.join(os.tmpdir(), 'verenu-client-'));
after(async () => { server.close(); await fs.rm(root, { recursive: true }); });

let dataDir, tokenFile, verenu;
beforeEach(async () => {
  grants = new Map(); answer = 'approved'; session = null; starts = 0; seen = null; requests = []; exitsAfterProof = false;
  dataDir = await fs.mkdtemp(path.join(root, 'data-'));
  tokenFile = path.join(dataDir, 'app', 'token');
  await writeSession({ version: 1, port: server.address().port, instance, secret });
  verenu = new Verenu({ name: 'Test app', tokenFile, dataDir });
});
const writeSession = (value) => fs.writeFile(path.join(dataDir, 'agent-session.json'), JSON.stringify(value), { mode: 0o600 });

test('connects once, asks only for dictation, and keeps the token private', async () => {
  let code;
  await verenu.connect({ onCode: (value) => { code = value; } });
  assert.equal(code, 'A1B2C3D4E5F6');
  assert.deepEqual(seen, { name: 'Test app', kind: 'app', scopes: ['dictation'] });
  if (process.platform !== 'win32') assert.equal((await fs.stat(tokenFile)).mode & 0o777, 0o600);
  await new Verenu({ name: 'Test app', tokenFile, dataDir }).connect({ onCode: () => assert.fail('asked again') });
});

test('returns the text after stop', async () => {
  await verenu.connect();
  const states = [];
  let dictation;
  // Each status call reports only the latest state, so stop once the first one has arrived.
  await new Promise((resolve) => { dictation = verenu.start({ onState: (state) => { states.push(state); resolve(); } }); });
  dictation = await dictation;
  assert.equal(await dictation.stop(), 'Hello, world.');
  assert.deepEqual(states, ['recording', 'done']);
});

test('reports the level, and the text when the user stops in Verenu', async () => {
  await verenu.connect();
  let dictation;
  const level = await new Promise((resolve) => { dictation = verenu.start({ onLevel: resolve }); });
  dictation = await dictation;
  assert.equal(level, 0.5);
  finish({ state: 'done', text: 'Stopped elsewhere.' });
  assert.equal(await dictation.text, 'Stopped elsewhere.');
});

test('cancels through cancel() and through an abort signal', async () => {
  await verenu.connect();
  const first = await verenu.start();
  await first.cancel();
  await assert.rejects(first.text, { code: 'cancelled_by_app' });
  session = null;
  const controller = new AbortController();
  const second = await verenu.start({ signal: controller.signal });
  controller.abort();
  await assert.rejects(second.text, { code: 'cancelled_by_app' });
  await assert.rejects(verenu.start({ signal: controller.signal }), { name: 'AbortError' });
  assert.equal(starts, 2);
});

test('reports denied, busy, revoked and not running as codes', async () => {
  answer = 'denied_or_expired';
  await assert.rejects(verenu.connect(), { code: 'denied' });
  assert.equal(await verenu.isConnected(), false);
  await assert.rejects(verenu.start(), { code: 'unauthorized' });
  answer = 'approved';
  await verenu.connect();
  await verenu.start();
  await assert.rejects(verenu.start(), { code: 'busy' });
  finish({ state: 'done', text: '' });
  grants.clear();
  await assert.rejects(verenu.start(), { code: 'unauthorized' });
});

test('sends nothing but a status request to a server that cannot prove it is Verenu', async () => {
  await verenu.connect();
  await writeSession({ version: 1, port: server.address().port, instance, secret: 'cd'.repeat(32) });
  requests = [];
  assert.equal(await verenu.isRunning(), false);
  await assert.rejects(verenu.ready(), { code: 'not_running' });
  assert.ok(requests.length && requests.every((url) => url.startsWith('/v1/status?')));
});

test('never sends the token to a program that takes the port after the proof', async () => {
  await verenu.connect();
  exitsAfterProof = true;
  requests = [];
  await assert.rejects(verenu.ready(), { code: 'not_running' });
  await assert.rejects(new Verenu({ name: 'Other', tokenFile: `${tokenFile}2`, dataDir }).connect(), { code: 'not_running' });
  assert.ok(requests.length === 2 && requests.every((url) => url.startsWith('/v1/status?')));
});

test('disconnect gives up access and removes the token', async () => {
  await verenu.connect();
  await verenu.disconnect();
  assert.equal(grants.size, 0);
  await assert.rejects(fs.stat(tokenFile), { code: 'ENOENT' });
});
