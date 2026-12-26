import assert from 'node:assert/strict';
import test from 'node:test';
import { sessionLaunch, sessionTauriConfig, sharedTauriConfig } from '../../scripts/verification/session-config.mjs';

const a = { id: 'Session-A', localUrl: 'http://127.0.0.1:41001' };
const files = { config: '/sessions/a/tauri-session.json', shared: '/sessions/a/tauri-shared.json' };

test('browser sessions compile the shared config and load their own at startup', () => {
  const launch = sessionLaunch(files);
  assert.equal(launch.cli[launch.cli.indexOf('--config') + 1], files.shared);
  assert.equal(launch.cli.includes(files.config), false);
  assert.deepEqual(launch.env, { VERENU_DEV_TAURI_CONFIG: files.config });
  assert.ok(launch.cli.includes('--no-dev-server-wait') && launch.waitForFrontend);
});

test('the shared config carries nothing that differs between sessions', () => {
  const text = JSON.stringify(sharedTauriConfig);
  for (const session of [a, { id: 'Session-B', localUrl: 'http://127.0.0.1:41002' }]) {
    assert.equal(text.includes(session.id.toLowerCase()), false);
    assert.equal(text.includes(session.localUrl), false);
  }
  assert.notEqual(sharedTauriConfig.identifier, 'com.verenu.app');
});

test('each session keeps its own identifier and frontend URL', () => {
  const config = sessionTauriConfig(a);
  assert.equal(config.identifier, 'com.verenu.session.session-a');
  assert.equal(config.build.devUrl, a.localUrl);
  assert.equal(config.app.windows[0].visible, false);
});

test('native sessions still compile their own origin into remote capabilities', () => {
  const launch = sessionLaunch({ ...files, native: true });
  assert.equal(launch.cli[launch.cli.indexOf('--config') + 1], files.config);
  assert.ok(launch.cli.includes('native-testing'));
  assert.deepEqual(launch.env, {});
  const security = sessionTauriConfig({ ...a, native: true }).app.security;
  assert.deepEqual(security.capabilities.at(-1).remote.urls, [`${a.localUrl}/*`]);
});

test('a prebuilt backend skips the CLI and loads the session config', () => {
  const launch = sessionLaunch({ ...files, prebuilt: '/build/verenu' });
  assert.equal(launch.cli, undefined);
  assert.deepEqual(launch.env, { VERENU_DEV_TAURI_CONFIG: files.config });
});
