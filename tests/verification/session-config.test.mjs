import assert from 'node:assert/strict';
import test from 'node:test';
import { sessionLaunch } from '../../scripts/verification/session-config.mjs';

const files = { config: '/sessions/a/tauri-session.json', shared: '/sessions/a/tauri-shared.json' };

test('browser sessions compile the shared config and load their own at startup', () => {
  const launch = sessionLaunch(files);
  assert.equal(launch.cli[launch.cli.indexOf('--config') + 1], files.shared);
  assert.equal(launch.cli.includes(files.config), false);
  assert.deepEqual(launch.env, { VERENU_DEV_TAURI_CONFIG: files.config });
  assert.ok(launch.cli.includes('--no-dev-server-wait') && launch.waitForFrontend);
});
