import assert from 'node:assert/strict';
import test from 'node:test';
import vm from 'node:vm';
import { verifyNativePill } from '../../scripts/verification/native-pill.mjs';

const capsule = { x: 137, y: 154, left: 137, top: 154, right: 263, bottom: 186, width: 126, height: 32 };

test('native pill waits for its load before the first page execution', async () => {
  const stop = new Error('stop after load ordering check');
  const events = [];
  const browser = {
    command: async (_method, _path, body) => { events.push(body.handle); },
    execute: async () => { events.push('execute'); throw stop; },
  };
  await assert.rejects(verifyNativePill({ browser, invoke: async () => { events.push('invoke'); },
    waitForPillLoad: async () => { events.push('load'); }, directory: '.', screenshot: async () => {} }), error => error === stop);
  assert.deepEqual(events.slice(0, 5), ['main', 'invoke', 'pill', 'load', 'execute']);
});

test('native pill diagnostics preserve exceptions with read-only messages', async () => {
  const original = new DOMException('Native timeout', 'TimeoutError');
  let first = true;
  const browser = {
    command: async () => { if (first) { first = false; throw original; } },
    execute: async () => ({ readyState: 'complete', root: true, pill: true, bridge: true }),
  };
  await assert.rejects(verifyNativePill({ browser, invoke: async () => {}, directory: '.', screenshot: async () => {} }),
    error => error === original);
});

for (const failure of ['window', 'idle']) {
  test(`native pill diagnostics preserve the original error when ${failure} cleanup fails`, async () => {
    const original = new DOMException('Native timeout', 'TimeoutError');
    const cleanup = new Error('Cleanup failed');
    let first = true;
    const browser = {
      command: async () => {
        if (first) { first = false; throw original; }
        if (failure === 'window') throw cleanup;
      },
      execute: async () => null,
    };
    await assert.rejects(verifyNativePill({
      browser, invoke: async () => { if (failure === 'idle') throw cleanup; },
      directory: '.', screenshot: async () => {},
    }), error => error === original);
  });
}

for (const [missing, message] of [
  ['pill', 'Visible native pill is missing'],
  ['visible-pill', 'Native pill is not visible: state=handsfree, opacity=0'],
  ['interactive-pill', 'Interactive native pill is missing'],
]) {
  test(`native pill verification reports a missing ${missing} as an assertion`, async () => {
    let measurements = 0;
    const browser = {
      command: async () => {},
      execute: async script => {
        if (script.includes("document.readyState === 'complete'")) return true;
        measurements++;
        const pillMissing = missing === 'pill' || (missing === 'interactive-pill' && measurements > 1);
        return vm.runInNewContext(`(() => { ${script} })()`, {
          innerWidth: 400,
          innerHeight: 200,
          document: {
            querySelector: selector => selector === '.pill'
              ? pillMissing ? null : { getBoundingClientRect: () => ({ toJSON: () => capsule }) }
              : { dataset: { state: 'handsfree' }, style: { opacity: missing === 'visible-pill' ? '0' : '1' } },
            querySelectorAll: () => [],
          },
        });
      },
    };
    await assert.rejects(verifyNativePill({
      browser,
      invoke: async () => ({ state: 'handsfree', interactive: true, rect: [137, 154, 126, 32],
        appIcon: { windowClass: 'Verenu', matchesMain: true } }),
      directory: '.',
      screenshot: async () => { throw new Error('Missing DOM must fail before capturing screenshots'); },
    }), error => error.code === 'ERR_ASSERTION' && error.message === message);
  });
}
