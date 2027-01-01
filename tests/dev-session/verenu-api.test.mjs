import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import fs from 'node:fs/promises';
import http from 'node:http';
import path from 'node:path';
import test from 'node:test';
import { root } from '../../scripts/verification/identity.mjs';
import { invokeSession, startOwnedSession } from '../../scripts/verification/session.mjs';

test('a dev session never reaches api.verenu.com', { timeout: 960_000 }, async () => {
  const directory = path.join(root, 'test-results', `verenu-api-${randomUUID()}`);
  // Every outside request from the backend goes through this proxy, which
  // records the host and refuses it. A regression never leaves this machine.
  const hosts = [];
  const proxy = http.createServer((request, response) => { hosts.push(request.url); response.writeHead(403).end(); });
  proxy.on('connect', (request, socket) => { hosts.push(request.url); socket.on('error', () => {}); socket.end('HTTP/1.1 403 Forbidden\r\n\r\n'); });
  await new Promise((resolve) => proxy.listen(0, '127.0.0.1', resolve));
  const url = `http://127.0.0.1:${proxy.address().port}`;
  const overrides = { HTTPS_PROXY: url, https_proxy: url, NO_PROXY: '127.0.0.1,localhost', no_proxy: '127.0.0.1,localhost', VERENU_DEV_GITHUB: 'live' };
  const previous = Object.fromEntries(Object.keys(overrides).map((name) => [name, process.env[name]]));
  Object.assign(process.env, overrides);
  let session;
  try {
    await fs.mkdir(directory, { recursive: true });
    session = await startOwnedSession({ id: `verenu-api-${randomUUID()}`, directory, synthetic: true });
    const consent = await invokeSession(session, 'get_consent_state');
    // With the terms accepted, only the build guard stops these.
    await invokeSession(session, 'accept_legal', { termsVersion: consent.termsVersion, privacyVersion: consent.privacyVersion });
    const results = [];
    for (const command of ['check_provider_status', 'check_global_message', 'check_verenu_api_health', 'check_provider_status_raw', 'check_connectivity']) {
      // A refused request can reject the command. Report the host, not that.
      results.push(await invokeSession(session, command).catch((error) => error.message));
    }
    assert.deepEqual(hosts.filter((host) => host.includes('api.verenu.com')), []);
    assert.deepEqual(results.slice(0, 3), [[], null, false]);
    // The connectivity check's GitHub probe shows the proxy sees backend traffic.
    assert.ok(hosts.includes('github.com:443'), `Proxy saw: ${hosts}`);
  } finally {
    await session?.stop();
    for (const [name, value] of Object.entries(previous)) {
      if (value === undefined) delete process.env[name];
      else process.env[name] = value;
    }
    proxy.closeAllConnections();
    proxy.close();
  }
});
