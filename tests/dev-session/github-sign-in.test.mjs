import assert from 'node:assert/strict';
import { randomBytes, randomUUID } from 'node:crypto';
import fs from 'node:fs/promises';
import http from 'node:http';
import path from 'node:path';
import test from 'node:test';
import { invoke as agent } from '../../Agent-Skills/verenu-control/scripts/verenu-agent.mjs';
import { root } from '../../scripts/verification/identity.mjs';
import { startOwnedSession } from '../../scripts/verification/session.mjs';
import { CANARY, PRIVATE_COUNT, USER_CODE, startGithub, startProxy } from './helpers/github.mjs';

const freePort = () => new Promise((resolve, reject) => {
  const server = http.createServer().once('error', reject).listen(0, '127.0.0.1', () => { const { port } = server.address(); server.close(() => resolve(port)); });
});

async function everyFile(folder) {
  const entries = await fs.readdir(folder, { withFileTypes: true, recursive: true });
  return Promise.all(entries.filter((entry) => entry.isFile()).map(async (entry) => ({ name: entry.name, text: (await fs.readFile(path.join(entry.parentPath, entry.name))).toString('latin1') })));
}

/** A running Verenu, a stand-in for GitHub, and everything that came out of Verenu. */
async function withSession(environment, run) {
  const directory = path.join(root, 'test-results', `github-sign-in-${randomUUID()}`);
  const [github, proxy] = [await startGithub(), await startProxy()];
  const grant = { VERENU_AGENT_TEST_SYNTHETIC: '1', VERENU_AGENT_TOKEN: randomBytes(32).toString('hex'), VERENU_AGENT_PORT: String(await freePort()) };
  const changes = { ...proxy.environment, ...grant, VERENU_DEV_GITHUB: github.url, ...environment };
  const previous = Object.fromEntries(Object.keys(changes).map((name) => [name, process.env[name]]));
  Object.assign(process.env, changes);
  let session;
  try {
    await fs.mkdir(directory, { recursive: true });
    session = await startOwnedSession({ id: `github-sign-in-${randomUUID()}`, directory, synthetic: true });
    /** What each part of Verenu said, by name. */
    const said = [];
    const request = async (route, init = {}) => {
      const response = await fetch(new URL(`/__verenu_dev${route}`, session.access.localAccessUrl), { ...init, headers: { Authorization: `Bearer ${session.access.token}`, 'Content-Type': 'application/json' }, signal: AbortSignal.timeout(60_000) });
      return { ok: response.ok, body: await response.text() };
    };
    const invoke = async (command, args = {}) => {
      const { ok, body } = await request('/invoke', { method: 'POST', body: JSON.stringify({ command, args }) });
      said.push({ from: command, text: body });
      if (!ok) throw new Error(body);
      return JSON.parse(body);
    };
    const until = async (what, seconds = 30) => {
      const end = Date.now() + seconds * 1000;
      for (;;) {
        const state = await invoke('github_sign_in_state');
        if (what(state)) return state;
        assert.ok(Date.now() < end, JSON.stringify(state));
        await new Promise((resolve) => setTimeout(resolve, 200));
      }
    };
    const consent = await invoke('get_consent_state');
    await invoke('accept_legal', { termsVersion: consent.termsVersion, privacyVersion: consent.privacyVersion });
    await invoke('set_dev_logging_enabled', { enabled: true });
    await run({ github, invoke, until, request, said, started: directory, data: path.join(session.directory, 'data') });
    assert.deepEqual(proxy.hosts.filter((host) => /github/i.test(host)), [], 'nothing was sent to the real GitHub');
  } finally {
    await session?.stop();
    for (const [name, value] of Object.entries(previous)) { if (value === undefined) delete process.env[name]; else process.env[name] = value; }
    proxy.stop();
    github.stop();
  }
}

test('a login never leaves Rust and the secret store, and private counts stay where they belong', { timeout: 960_000 }, async () => {
  await withSession({}, async ({ github, invoke, until, request, said, started, data }) => {
    const names = ['verenu:github-sign-in', 'verenu:agent-settings-changed', 'verenu:diagnostics', 'verenu:log'];
    for (const name of names) await request('/listen', { method: 'POST', body: JSON.stringify({ event: name }) });

    const before = await invoke('github_sign_in_state');
    assert.deepEqual([before.available, before.signedIn, before.code], [true, false, null]);
    const pending = await invoke('github_sign_in_start');
    assert.equal(pending.code, USER_CODE);
    assert.ok(!pending.signedIn && !('deviceCode' in pending));
    // Somebody else on this computer cannot interfere.
    const change = { key: 'github_username', value: 'somebody-else', expected: { github_username: '' } };
    await assert.rejects(agent('save_setting', change));
    github.signIn.approved = true;
    const state = await until(({ signedIn }) => signedIn);
    assert.deepEqual([state.login, state.code], ['octo-fixture', null]);

    const graph = await invoke('get_github_commits');
    assert.equal(graph.source, 'signed_in');
    assert.ok(graph.daily.length === 90 && graph.daily.every((day) => day.commits === PRIVATE_COUNT));
    await invoke('get_github_commits', { refresh: true }).catch(() => {});

    const look = async () => {
      // None of these may fail, or nobody would notice that an output is not looked at any more.
      for (const [command, args] of [['get_all_settings'], ['get_setting', { key: 'github_username' }], ['get_recent_logs', { limit: 1000 }], ['get_diagnostics_snapshot'], ['get_stats'], ['get_insights', { days: 30 }], ['sync_get_diagnostics'], ['access_list'], ['github_sign_in_state']]) await invoke(command, args);
      for (const key of ['github_sign_in', 'github_commit_cache', 'github_login']) await assert.rejects(invoke('get_setting', { key }), undefined, key);
      said.push({ from: 'logs', text: (await request('/logs')).body }, { from: 'events', text: (await request('/events?after=0')).body });
      for (const [operation, args] of [['describe'], ['get_all_settings'], ['diagnostics.snapshot'], ['diagnostics.logs', { limit: 1000 }], ['diagnostics.dictations']]) {
        said.push({ from: `agent ${operation}`, text: JSON.stringify(await agent(operation, args)) });
      }
    };
    await look();
    change.expected = { github_username: 'octo-fixture' };
    await assert.rejects(agent('save_setting', change), /signed in/i);
    for (const operation of ['github_sign_in_state', 'github_sign_in_start', 'github_sign_in_close', 'github_sign_out', 'get_github_commits']) await assert.rejects(agent(operation), undefined, operation);
    assert.ok((await invoke('github_sign_in_state')).signedIn, 'an agent ended nothing');

    const files = await everyFile(data);
    for (const { name, text } of await everyFile(started)) assert.ok(!text.includes(CANARY) && !text.includes(USER_CODE) && !text.includes(String(PRIVATE_COUNT)), `what Verenu printed is in ${name}`);
    assert.ok(files.some(({ name }) => name === 'settings.json') && files.some(({ text }) => text.startsWith('SQLite format 3')) && files.some(({ name }) => /log/i.test(name)), files.map(({ name }) => name).join(' '));
    for (const { name, text } of files) {
      assert.ok(!text.includes(CANARY), `a token is in ${name}`);
      assert.equal(text.includes(String(PRIVATE_COUNT)), name === 'settings.json', `private counts in ${name}`);
    }

    github.signIn.revokeStatus = 503;
    const out = await invoke('github_sign_out');
    assert.ok(!out.signedIn && out.notice.manage && /did not confirm/.test(out.notice.text), JSON.stringify(out));
    await look();
    for (const { name, text } of await everyFile(data)) assert.ok(!text.includes(CANARY) && !text.includes(String(PRIVATE_COUNT)), name);
    const open = await invoke('get_github_commits');
    assert.deepEqual([open.source, open.daily[0].commits], ['contributions', 2], 'back to the public calendar');

    // "Delete my data" stops before it deletes anything, as long as GitHub may accept a login.
    await assert.rejects(invoke('delete_my_data'), /github_login_not_canceled/);
    assert.equal((await invoke('get_consent_state')).status, 'accepted');
    assert.equal(await invoke('get_setting', { key: 'github_username' }), 'octo-fixture');

    assert.ok(said.length > 30);
    for (const { from, text } of said) {
      assert.ok(!text.includes(CANARY), `a token is in the answer of ${from}`);
      if (from !== 'get_github_commits') assert.ok(!text.includes(String(PRIVATE_COUNT)), `private counts in the answer of ${from}`);
      if (!from.startsWith('github_sign_in')) assert.ok(!text.includes(USER_CODE), `the code is in the answer of ${from}`);
    }
    const logs = said.filter(({ from }) => from === 'logs').map(({ text }) => text).join('');
    assert.ok(logs.length > 200, 'there are logs to look at');
  });
});

test('without a secret store that works nobody is asked to sign in', { timeout: 960_000 }, async () => {
  for (const [store, words] of [['missing', /no place on this device/], ['locked', /is locked/]]) {
    await withSession({ VERENU_DEV_GITHUB_STORE: store }, async ({ github, invoke }) => {
      await assert.rejects(invoke('github_sign_in_start'), words);
      assert.deepEqual(github.signIn.sent, []);
      const state = await invoke('github_sign_in_state');
      assert.deepEqual([state.signedIn, state.code], [false, null]);
      await invoke('save_setting', { key: 'github_username', value: 'fixture-user' });
      assert.equal((await invoke('get_github_commits')).source, 'contributions', 'the username still works');
    });
  }
});
