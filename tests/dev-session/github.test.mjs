import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import fs from 'node:fs/promises';
import path from 'node:path';
import test from 'node:test';
import { root } from '../../scripts/verification/identity.mjs';
import { startOwnedSession } from '../../scripts/verification/session.mjs';
import { startGithub, startProxy } from './helpers/github.mjs';

const files = (version) => [`Verenu_${version}_amd64.AppImage`, `verenu-${version.replace('-', '_')}-1-x86_64.pkg.tar.zst`, `Verenu_${version}_x64-setup.exe`, `Verenu_${version}_x64_en-US.msi`, `Verenu_${version}_Apple_Silicon.dmg`, `Verenu_${version}_Intel.dmg`];

test('updates and contributions ask GitHub rarely, and only the stand-in', { timeout: 960_000 }, async (t) => {
  const directory = path.join(root, 'test-results', `github-${randomUUID()}`);
  const [github, proxy] = [await startGithub(), await startProxy()];
  const changes = { ...proxy.environment, VERENU_DEV_GITHUB: github.url };
  const previous = Object.fromEntries(Object.keys(changes).map((name) => [name, process.env[name]]));
  Object.assign(process.env, changes);
  let session;
  try {
    await fs.mkdir(directory, { recursive: true });
    session = await startOwnedSession({ id: `github-${randomUUID()}`, directory, synthetic: true });
    const invoke = async (command, args = {}) => {
      const response = await fetch(new URL('/__verenu_dev/invoke', session.access.localAccessUrl), { method: 'POST', headers: { Authorization: `Bearer ${session.access.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ command, args }), signal: AbortSignal.timeout(30_000) });
      const body = await response.text();
      if (!response.ok) throw new Error(body);
      return JSON.parse(body);
    };
    const check = (automatic) => invoke('check_for_update', automatic ? { automatic: true } : {});
    const consent = await invoke('get_consent_state');
    await invoke('accept_legal', { termsVersion: consent.termsVersion, privacyVersion: consent.privacyVersion });
    await invoke('save_setting', { key: 'beta_updates_enabled', value: true });
    const release = (version) => ({ version, files: files(version) });

    await t.test('nothing new costs one request, and then none for hours', async () => {
      github.releases = [release('0.1.0-beta.1')];
      github.requests();
      assert.equal(await check(true), null);
      assert.deepEqual(github.requests(), ['/Verenu/Verenu/releases.atom']);
      for (let opened = 0; opened < 20; opened += 1) assert.equal(await check(true), null);
      assert.deepEqual(github.requests(), []);
      await check(false);
      assert.equal(github.requests().length, 1, 'a button press asks');
    });

    await t.test('an update is found and points at the official file', async () => {
      github.releases.unshift(release('99.0.0-beta.1'));
      const update = await check(false);
      assert.equal(update.version, '99.0.0-beta.1');
      assert.ok(update.downloadUrl.startsWith('https://github.com/Verenu/Verenu/releases/download/Verenu-99.0.0-beta.1/'));
      github.requests();
      assert.equal((await check(true)).version, '99.0.0-beta.1');
      assert.deepEqual(github.requests(), []);
    });

    await t.test('the contributions of a user are read once', async () => {
      await invoke('save_setting', { key: 'github_username', value: 'fixture-user' });
      const graph = await invoke('get_github_commits');
      assert.equal(graph.source, 'contributions');
      assert.ok(graph.daily.length === 90 && graph.daily.every((day) => day.commits === 2));
      assert.ok(github.requests().every((asked) => asked === '/users/fixture-user/contributions'));
      await invoke('get_github_commits');
      assert.deepEqual(github.requests(), []);
    });

    await t.test('a limit says when to try again and stops automatic requests', async () => {
      const text = 'Your network has asked GitHub too often. Try again in 40 minutes.';
      const reset = Math.floor(Date.now() / 1000) + 2390;
      for (const limit of [{ status: 429, headers: { 'Retry-After': '2400' } }, { status: 403, headers: { 'X-RateLimit-Remaining': '0', 'X-RateLimit-Reset': String(reset) } }]) {
        github.limit = limit;
        await assert.rejects(check(false), (error) => error.message.includes(text));
      }
      github.requests();
      // A channel that nothing is known about yet.
      await invoke('save_setting', { key: 'beta_updates_enabled', value: false });
      await assert.rejects(check(true), (error) => error.message.includes('Try again in 40 minutes.'));
      assert.deepEqual(github.requests(), [], 'no request while GitHub refuses');
      const graph = await invoke('get_github_commits', { refresh: true }).catch((error) => error);
      assert.ok(!github.requests().some((asked) => asked.startsWith('/search') || asked === '/users/fixture-user'), 'the API is not asked instead');
      assert.ok(graph);
    });

    const real = proxy.hosts.filter((host) => /github/i.test(host));
    assert.deepEqual(real, [], 'nothing was sent to the real GitHub');
  } finally {
    await session?.stop();
    for (const [name, value] of Object.entries(previous)) {
      if (value === undefined) delete process.env[name];
      else process.env[name] = value;
    }
    proxy.stop();
    github.stop();
  }
});
