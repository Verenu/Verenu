import test from 'node:test';
import assert from 'node:assert/strict';
import { invoke, request } from './helpers/session.mjs';

test('native IPC remains usable after sustained concurrent handle lifetimes', { timeout: 120_000 }, async () => {
  const before = await invoke('get_contexts');
  const beforeSettings = await invoke('get_all_settings');
  await Promise.all(Array.from({ length: 8 }, async () => {
    for (let batch = 0; batch < 64; batch++) {
      const [contexts, settings, memory] = await Promise.all(['get_contexts', 'get_all_settings', 'get_memory_mb'].map(command => invoke(command)));
      assert.deepEqual(contexts, before);
      assert.deepEqual(settings, beforeSettings);
      assert.equal(typeof memory, 'number');
      assert.ok(Number.isFinite(memory) && memory >= 0);
    }
  }));
  assert.deepEqual(await invoke('get_contexts'), before);
});

test('concurrent appearance updates keep UI-thread icon handling and worker alive', { timeout: 60_000 }, async () => {
  const before = await invoke('get_setting', { key: 'appearance_mode' });
  try {
    for (let batch = 0; batch < 24; batch++) {
      await Promise.all(['light', 'dark', 'system'].map(value => invoke('save_setting', { key: 'appearance_mode', value })));
      await invoke('get_setting', { key: 'appearance_mode' });
    }
    const response = await request('/session');
    assert.equal(response.status, 200);
    assert.equal((await response.json()).transport, 'rust-live');
  } finally { await invoke('save_setting', { key: 'appearance_mode', value: before ?? 'system' }); }
});

test('concurrent browser polling and native commands keep the worker alive', { timeout: 60_000 }, async () => {
  const send = async (route, body) => {
    const response = await request(route, { method: body ? 'POST' : 'GET', headers: { 'Content-Type': 'application/json' }, body: body && JSON.stringify(body) });
    assert.equal(response.status, 200, route);
    await response.json();
  };
  for (let batch = 0; batch < 40; batch++) {
    await Promise.all(Array.from({ length: 32 }, (_, index) => {
      if (index % 3 === 0) return send('/events?after=0');
      if (index % 3 === 1) return send('/listen', { event: 'verenu:transcribed' });
      return send('/invoke', { command: 'get_default_cleanup_prompt', args: { intensity: 'light' } });
    }));
  }
  await send('/session');
});
