import { test, expect } from './fixtures.mjs';

const LONG = 'The transcription provider rejected this request because the saved key has expired. Open settings, add a new key, then retry. '.repeat(3);

/** Opens pill.html against a stand-in for the native side. */
async function openPill(page, session, { edge = 'bottom', runs = 99 } = {}) {
  await page.setViewportSize({ width: 400, height: 200 });
  await page.addInitScript(({ edge, runs }) => {
    localStorage.setItem('verenu:pill-runs', String(runs));
    let id = 0;
    const callbacks = new Map();
    const listeners = new Map();
    const calls = [];
    window.__TAURI_INTERNALS__ = {
      transformCallback(callback) { callbacks.set(++id, callback); return id; },
      unregisterCallback() {},
      invoke(command, args) {
        if (command === 'plugin:event|listen') {
          listeners.set(args.event, [...(listeners.get(args.event) ?? []), callbacks.get(args.handler)]);
          return Promise.resolve(args.handler);
        }
        calls.push([command, args]);
        return Promise.resolve(null);
      },
    };
    const emit = (event, payload) => { for (const handler of listeners.get(event) ?? []) handler({ event, payload, id: 0 }); };
    const snapshot = {
      state: 'idle', context: null, cleanup: null, message: null, stage: null, edge, monitor_scale: null,
      revision: 0, state_revision: 0, context_revision: 0, message_revision: 0, stage_revision: 0,
    };
    window.native = {
      calls, emit,
      ready: () => calls.some(([command]) => command === 'frontend_ready'),
      send(change) {
        const revision = ++snapshot.revision;
        for (const key of ['state', 'context', 'message', 'stage']) if (key in change) snapshot[`${key}_revision`] = revision;
        Object.assign(snapshot, change);
        emit('pill-snapshot', { ...snapshot });
      },
    };
  }, { edge, runs });
  await page.goto(new URL('/pill.html', session.access.localAccessUrl).toString());
  await page.waitForFunction(() => window.native.ready());
  return {
    send: change => page.evaluate(change => window.native.send(change), change),
    calls: name => page.evaluate(name => window.native.calls.filter(([command]) => command === name).map(([, args]) => args ?? null), name),
    clear: () => page.evaluate(() => { window.native.calls.length = 0; }),
    stage: page.locator('.stage'),
    box: () => page.locator('.pill').evaluate(node => { const { x, y, width, height } = node.getBoundingClientRect(); return { x, y, width, height }; }),
  };
}

/**
 * Resolves once the capsule has kept one box, and stopped fading, for a few frames. Frames and not
 * milliseconds, because on a busy machine they come late and the capsule waits for them halfway.
 */
async function settle(pill) {
  await pill.stage.evaluate(async stage => {
    const capsule = stage.querySelector('.pill');
    let last = '';
    for (let same = 0; same < 4;) {
      await new Promise(done => requestAnimationFrame(done));
      const now = JSON.stringify([capsule.getBoundingClientRect(), stage.style.opacity]);
      same = now === last ? same + 1 : 0;
      last = now;
    }
  });
  return pill.box();
}

test('shows a voice in the accent color', async ({ page, session }) => {
  const pill = await openPill(page, session);
  const voice = () => page.evaluate(() => getComputedStyle(document.querySelector('.tones').children[3]).color);
  const wear = accent => page.evaluate(accent => window.native.emit('verenu:accent-color-changed', accent), accent);
  await page.emulateMedia({ colorScheme: 'light' });
  expect(await voice()).toBe('rgb(0, 0, 0)');
  await page.emulateMedia({ colorScheme: 'dark' });
  await expect.poll(voice).toBe('rgb(255, 255, 255)');
  // An accent that reads well on the pill is not changed. A dark one is, only as far as it needs.
  await wear('#FF8F80');
  expect(await voice()).toBe('rgb(255, 143, 128)');
  await wear('#3A1010');
  const [red, , blue] = (await voice()).match(/[\d.]+/g).map(Number);
  expect(red).toBeGreaterThan(100);
  expect(red).toBeGreaterThan(blue);
  await page.emulateMedia({ colorScheme: 'light' });
  await wear('#B91C1C');
  await expect.poll(voice).toBe('rgb(185, 28, 28)');
  await page.emulateMedia({ colorScheme: 'dark' });
  await wear(null);
  await expect.poll(voice).toBe('rgb(255, 255, 255)');
  // The picture on screen has the color too, not only the token.
  await wear('#2F9E58');
  await pill.send({ state: 'handsfree' });
  await settle(pill);
  const green = await page.evaluate(async () => {
    for (let frame = 0; frame < 60; frame++) {
      window.native.emit('audio-envelope', { levels: [0.2, 0.3, 0.2, 0.3, 0.2], voice: true, raw: 0.1 });
      await new Promise(done => requestAnimationFrame(done));
    }
    const canvas = document.querySelector('canvas');
    const { data } = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height);
    let count = 0;
    for (let i = 0; i < data.length; i += 4) if (data[i + 3] > 200 && data[i + 1] > data[i] + 40 && data[i + 1] > data[i + 2] + 20) count++;
    return count;
  });
  expect(green).toBeGreaterThan(50);
});

for (const scale of [1, 1.25, 1.5, 1.75, 2]) {
  test.describe(`at ${scale}x`, () => {
    test.use({ deviceScaleFactor: scale });
    for (const edge of ['bottom', 'left']) {
      test(`draws twelve crisp bars that follow the voice on the ${edge} edge`, async ({ page, session }) => {
        const pill = await openPill(page, session, { edge });
        await pill.send({ state: 'handsfree' });
        await expect(pill.stage).toHaveAttribute('data-state', 'handsfree');
        const box = await settle(pill);
        await page.evaluate(() => {
          let sample = 0;
          setInterval(() => window.native.emit('audio-envelope', {
            levels: Array.from({ length: 5 }, () => 0.002 + 0.4 * Math.abs(Math.sin(sample++ * 0.13)) ** 3), voice: true, raw: 0.1,
          }), 50);
        });
        // Reads one line of pixels through the middle of every bar.
        const read = () => page.evaluate(({ box, edge }) => {
          const canvas = document.querySelector('canvas');
          const ratio = devicePixelRatio;
          const across = edge === 'bottom';
          const middle = Math.round((across ? box.y + box.height / 2 : box.x + box.width / 2) * ratio);
          const [from, to] = across ? [box.x + 28, box.x + box.width - 32] : [box.y + 28, box.y + box.height - 32];
          const start = Math.round(from * ratio);
          const length = Math.round(to * ratio) - start;
          const context = canvas.getContext('2d');
          const line = across ? context.getImageData(start, middle, length, 1) : context.getImageData(middle, start, 1, length);
          const values = Array.from({ length }, (_, i) => line.data[i * 4] + line.data[i * 4 + 1] + line.data[i * 4 + 2]);
          const body = values[0];
          const far = Math.max(...values.map(value => Math.abs(value - body)));
          const cover = values.map(value => Math.abs(value - body) / far);
          const bars = [];
          let run = 0;
          for (const value of [...cover, 0]) { if (value > 0.5) run++; else if (run) { bars.push(run); run = 0; } }
          return { bars, soft: cover.filter(value => value > 0.08 && value < 0.92).length };
        }, { box, edge });
        await expect.poll(async () => (await read()).bars.length).toBe(12);
        await expect.poll(async () => (await read()).soft).toBe(0);
        const { bars } = await read();
        expect(new Set(bars).size).toBe(1);
      });
    }
  });
}

test('closes when the system says the pointer left, even without a page event', async ({ page, session }) => {
  const pill = await openPill(page, session);
  await pill.send({ state: 'handsfree', context: 'Everywhere', cleanup: 'light' });
  const box = await settle(pill);
  await page.mouse.move(box.x + box.width / 2 - 3, box.y + box.height / 2);
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await expect.poll(async () => (await pill.box()).width).toBeGreaterThan(box.width * 1.2);
  await page.evaluate(() => {
    window.native.emit('pill-pointer-left', null);
    // WebKitGTK repeats the last position around the time the pointer leaves.
    document.querySelector('.pill').dispatchEvent(new PointerEvent('pointermove', { bubbles: true }));
  });
  await expect.poll(async () => Math.abs((await pill.box()).width - box.width), { timeout: 1200 }).toBeLessThan(1);
  await settle(pill);
  expect(Math.abs((await pill.box()).width - box.width)).toBeLessThan(1);
});

test('opens on every edge without leaving the window or moving hands-free buttons', async ({ page, session }) => {
  const pill = await openPill(page, session);
  const names = ['Cancel', 'Confirm'];
  for (const edge of ['bottom', 'top', 'left', 'right']) {
    await pill.send({ edge, state: 'idle' });
    await expect(pill.stage).toHaveAttribute('data-state', 'idle');
    await page.waitForTimeout(250);
    await pill.send({ state: 'handsfree', context: 'Everywhere', cleanup: 'light' });
    const box = await settle(pill);
    const gap = { bottom: 200 - box.y - box.height, top: box.y, left: box.x, right: 400 - box.x - box.width }[edge];
    expect(Math.abs(gap - 14)).toBeLessThan(0.6);
    expect(box.width > box.height).toBe(edge === 'bottom' || edge === 'top');
    const spots = () => Promise.all(names.map(name => page.getByRole('button', { name, exact: true }).boundingBox()));
    const before = await spots();
    await page.mouse.move(box.x + box.width / 2 - 3, box.y + box.height / 2);
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await expect.poll(async () => (await pill.box()).width * (await pill.box()).height).toBeGreaterThan(box.width * box.height * 1.2);
    await settle(pill);
    const after = await spots();
    after.forEach((spot, i) => {
      expect(Math.abs(spot.x - before[i].x)).toBeLessThan(1);
      expect(Math.abs(spot.y - before[i].y)).toBeLessThan(1);
    });
    await expect(page.locator('.row', { hasText: 'Light cleanup' }).first()).toBeAttached();
    await page.mouse.move(200, 100);
    await page.mouse.move(edge === 'left' ? 399 : 0, edge === 'top' ? 199 : 0);
  }
});

for (const edge of ['bottom', 'top', 'left', 'right']) {
  test(`an error on the ${edge} edge is one line, explains itself on hover, and retries`, async ({ page, session }) => {
    const pill = await openPill(page, session, { edge });
    await pill.send({ state: 'error', message: LONG });
    const closed = await settle(pill);
    expect(closed.height).toBe(32);
    await expect(page.locator('.word', { hasText: 'Something went wrong' })).toHaveCount(1);
    const retry = page.getByRole('button', { name: 'Retry' });
    const dismiss = page.getByRole('button', { name: 'Dismiss' });
    const before = [await retry.boundingBox(), await dismiss.boundingBox()];
    await page.mouse.move(closed.x + closed.width / 2 - 3, closed.y + 16);
    await page.mouse.move(closed.x + closed.width / 2, closed.y + 16);
    await expect.poll(async () => (await pill.box()).height).toBeGreaterThan(100);
    const open = await settle(pill);
    expect(open.x).toBeGreaterThanOrEqual(0);
    expect(open.y).toBeGreaterThanOrEqual(0);
    expect(open.x + open.width).toBeLessThanOrEqual(400);
    expect(open.y + open.height).toBeLessThanOrEqual(200);
    await expect(page.locator('.row', { hasText: 'The transcription service rejected' }).first()).toHaveCSS('opacity', '1');
    [await retry.boundingBox(), await dismiss.boundingBox()].forEach((spot, i) => {
      expect(Math.abs(spot.x - before[i].x)).toBeLessThan(1);
      expect(Math.abs(spot.y - before[i].y)).toBeLessThan(1);
    });
    await retry.click();
    expect(await pill.calls('retry_transcription')).toHaveLength(1);
  });
}

test('tells each step as the backend reports it, and lists them all on request', async ({ page, session }) => {
  const pill = await openPill(page, session);
  const step = (id, kind, service, state, took, reason = null) => ({ id, kind, service, local: false, state, reason, age: 900, took });
  await pill.send({ state: 'processing', stage: 'transcribing', steps: [
    step(1, 'record', null, 'done', 3400), step(2, 'transcribe', 'Groq', 'failed', 300, 'provider_unavailable'),
    step(3, 'transcribe', 'Gemini', 'running', null),
  ] });
  await expect(pill.stage).toHaveAttribute('data-state', 'transcribing');
  await page.evaluate(() => window.native.emit('pill-hover', true));
  const row = text => page.locator('.row', { hasText: text });
  await expect(row('Sent to Gemini instead')).toHaveCSS('opacity', '1');
  await expect(row('Groq is having problems')).toHaveCSS('opacity', '1');
  await settle(pill);
  await page.getByRole('button', { name: 'Show every step' }).click();
  await expect(row('Recorded')).toHaveCSS('opacity', '1');
  await expect(row('Sent to Gemini instead')).toHaveCSS('opacity', '1');
  await page.evaluate(() => window.native.emit('pill-hover', false));
  await expect.poll(async () => (await pill.box()).height).toBeLessThan(40);
});

for (const reduced of [false, true]) {
  test(`the open list always ends on the newest words${reduced ? ' with reduced motion' : ''}`, async ({ page, session }) => {
    const pill = await openPill(page, session);
    await page.emulateMedia({ reducedMotion: reduced ? 'reduce' : 'no-preference' });
    const step = (id, kind, service, state, reason = null) => ({ id, kind, service, local: false, state, reason, age: 900, took: state === 'running' ? null : 400 });
    const send = (state, stage, ...steps) => pill.send({ state, stage, steps: [step(1, 'record', null, 'done'), ...steps] });
    const row = text => page.locator('.row .what', { hasText: text });
    await send('processing', 'transcribing', step(2, 'transcribe', 'Groq', 'running'));
    await page.evaluate(() => window.native.emit('pill-hover', true));
    await expect(row('Sent to Groq')).toHaveCSS('opacity', '1');
    // The words change and change back before the first ones have faded.
    await page.evaluate(async () => {
      const say = (service) => window.native.send({ steps: [{ id: 2, kind: 'transcribe', service, local: false, state: 'running', reason: null, age: 900, took: null }] });
      say('Gemini');
      await new Promise(requestAnimationFrame);
      say('Groq');
    });
    await page.waitForTimeout(500);
    await expect(row('Sent to Groq')).toHaveCSS('opacity', '1');
    await page.getByRole('button', { name: 'Show every step' }).click();
    const first = [step(2, 'transcribe', 'Groq', 'done')];
    await send('processing', 'cleaning', ...first, step(3, 'clean', 'Gemini', 'running'));
    await page.waitForTimeout(100);
    await send('processing', 'cleaning', ...first, step(3, 'clean', 'Gemini', 'failed', 'timeout'), step(4, 'clean', 'Groq', 'running'));
    await page.waitForTimeout(500);
    await expect(row('Gemini took too long')).toHaveCSS('opacity', '1');
    const rest = [step(3, 'clean', 'Gemini', 'failed', 'timeout'), step(4, 'clean', 'Groq', 'done')];
    await send('processing', 'pasting', ...first, ...rest, step(5, 'paste', 'Foot', 'running'));
    await page.waitForTimeout(40);
    await send('done', null, ...first, ...rest, step(5, 'paste', 'Foot', 'done'));
    await expect(row('Pasted into Foot')).toHaveCSS('opacity', '1');
    await expect(row('Pasting into Foot')).toHaveCount(0);
  });
}

test('shows a muted microphone in place of the check, which still finishes', async ({ page, session }) => {
  const pill = await openPill(page, session);
  await pill.send({ state: 'handsfree' });
  await settle(pill);
  const mute = () => page.evaluate(() => window.native.emit('audio-envelope', { levels: [0, 0, 0], voice: false, raw: 0 }));
  await expect.poll(async () => { await mute(); return pill.stage.getAttribute('data-sign'); }).toBe('micoff');
  await expect(page.locator('.confirm .micoff')).toBeVisible();
  await expect(page.locator('.word', { hasText: 'No mic input' })).toHaveCount(0);
  await page.getByRole('button', { name: 'Confirm', exact: true }).click();
  expect(await pill.calls('stop_handless_mode')).toHaveLength(1);
});

test('rotates as one object to another edge, also when it is sent back halfway', async ({ page, session }) => {
  const pill = await openPill(page, session);
  await pill.send({ state: 'handsfree' });
  await settle(pill);
  const seen = await page.evaluate(async () => {
    const capsule = document.querySelector('.pill');
    const frames = [];
    const watch = async (count) => {
      for (let i = 0; i < count; i++) {
        await new Promise(done => requestAnimationFrame(done));
        const matrix = new DOMMatrix(getComputedStyle(capsule).transform);
        const local = [...document.querySelectorAll('.control:enabled')].map(button => {
          const { x, y, width, height } = button.getBoundingClientRect();
          return new DOMPoint(x + width / 2, y + height / 2).matrixTransform(matrix.inverse());
        });
        const { x, y, width, height } = capsule.getBoundingClientRect();
        frames.push({
          angle: Math.atan2(matrix.b, matrix.a), middle: [x + width / 2, y + height / 2], bounds: [x, y, x + width, y + height],
          room: Math.min(...local.flatMap(at => [at.x, at.y, capsule.offsetWidth - at.x, capsule.offsetHeight - at.y])),
          level: Math.max(...[...document.querySelectorAll('.control:enabled .face')].map(face => face.getBoundingClientRect().width)),
        });
      }
    };
    window.native.send({ edge: 'left' });
    await watch(7);
    window.native.send({ edge: 'top' });
    await watch(7);
    window.native.send({ edge: 'right' });
    await watch(120);
    return frames;
  });
  expect(Math.max(...seen.map(frame => Math.abs(frame.angle)))).toBeGreaterThan(0.6);
  expect(Math.abs(seen.at(-1).angle)).toBeLessThan(0.001);
  for (const [i, frame] of seen.entries()) {
    // The buttons keep their place in the capsule, and their icons stay upright.
    expect(frame.room).toBeGreaterThan(14.5);
    expect(frame.level).toBeLessThan(24.5);
    expect(Math.min(...frame.bounds.slice(0, 2), 400 - frame.bounds[2], 200 - frame.bounds[3])).toBeGreaterThan(-0.5);
    if (i) expect(Math.hypot(frame.middle[0] - seen[i - 1].middle[0], frame.middle[1] - seen[i - 1].middle[1])).toBeLessThan(45);
  }
  const box = await pill.box();
  expect([box.width, box.height]).toEqual([32, 126]);
});

test('writes nothing where a button still passes, also when an open error is sent back', async ({ page, session }) => {
  const pill = await openPill(page, session);
  await pill.send({ state: 'error', message: 'No microphone detected' });
  await settle(pill);
  await page.evaluate(() => window.native.emit('pill-hover', true));
  await expect.poll(async () => (await pill.box()).height).toBeGreaterThan(60);
  await settle(pill);
  const crossings = await page.evaluate(async () => {
    const found = [];
    const strength = new Map();
    const opacity = node => Number(getComputedStyle(node).opacity);
    // Words that are on their way out are fine. New ones have to wait.
    const arriving = node => {
      const before = strength.get(node) ?? 0;
      strength.set(node, opacity(node));
      return opacity(node) > 0.2 && opacity(node) >= before;
    };
    const watch = async (count) => {
      for (let i = 0; i < count; i++) {
        await new Promise(done => requestAnimationFrame(done));
        const texts = [...document.querySelectorAll('.word, .row')].filter(arriving).flatMap(node => {
          const range = document.createRange();
          range.selectNodeContents(node);
          return node.textContent ? [...range.getClientRects()].map(rect => [node.textContent, rect]) : [];
        });
        for (const button of [...document.querySelectorAll('.control:enabled')].filter(node => opacity(node) > 0.2)) {
          const at = button.getBoundingClientRect();
          for (const [text, rect] of texts) {
            const over = Math.min(at.right, rect.right) - Math.max(at.left, rect.left) > 6 && Math.min(at.bottom, rect.bottom) - Math.max(at.top, rect.top) > 6;
            if (over) found.push(`${button.ariaLabel} over ${text}`);
          }
        }
      }
    };
    window.native.send({ edge: 'left' });
    await watch(4);
    window.native.send({ edge: 'bottom' });
    await watch(60);
    window.native.send({ edge: 'right' });
    await watch(90);
    return found;
  });
  expect(crossings).toEqual([]);
});

test('clears its words before anything passes them on the way to the opposite edge', async ({ page, session }) => {
  const pill = await openPill(page, session, { edge: 'left' });
  await pill.send({ state: 'error', message: 'HTTP 503 service unavailable' });
  await settle(pill);
  await page.evaluate(() => window.native.emit('pill-hover', true));
  await expect.poll(async () => (await pill.box()).height).toBeGreaterThan(60);
  await settle(pill);
  const crossings = await page.evaluate(async () => {
    const found = [];
    const opacity = node => Number(getComputedStyle(node).opacity);
    for (const edge of ['right', 'left', 'top', 'bottom']) {
      window.native.send({ edge });
      const start = performance.now();
      // Four trips have to fit in the five seconds an error stays after the pointer has gone.
      for (let i = 0; i < 45; i++) {
        await new Promise(done => requestAnimationFrame(done));
        // The old words need a few frames to fade out.
        if (performance.now() - start < 50) continue;
        const buttons = [...document.querySelectorAll('.control:enabled')].filter(node => opacity(node) > 0.3).map(node => [node.ariaLabel, node.getBoundingClientRect()]);
        for (const node of [...document.querySelectorAll('.word, .row')].filter(node => node.textContent && opacity(node) > 0.4)) {
          const range = document.createRange();
          range.selectNodeContents(node);
          const rect = range.getBoundingClientRect();
          for (const [name, at] of buttons) {
            const over = Math.min(at.right, rect.right) - Math.max(at.left, rect.left) > 6 && Math.min(at.bottom, rect.bottom) - Math.max(at.top, rect.top) > 6;
            if (over) found.push(`${edge} ${i}: ${name} over ${node.textContent}`);
          }
        }
      }
    }
    return found;
  });
  expect(crossings).toEqual([]);
  // It flew away from the pointer, so it lands closed, with its words back.
  expect((await settle(pill)).height).toBe(32);
  // The copy that faded out at takeoff keeps its text.
  const strengths = () => page.locator('.word', { hasText: 'Service isn’t answering' })
    .evaluateAll(nodes => nodes.map(node => Number(getComputedStyle(node).opacity)).filter(opacity => opacity > 0));
  await expect.poll(strengths).toEqual([1]);
});

test('keeps the sign and its words together while the capsule grows on the right edge', async ({ page, session }) => {
  const pill = await openPill(page, session, { edge: 'right' });
  await pill.send({ state: 'cancelled' });
  await settle(pill);
  const gaps = await page.evaluate(async () => {
    const capsule = document.querySelector('.pill');
    const word = [...document.querySelectorAll('.word')].find(node => node.textContent === 'Cancelled');
    const read = () => word.getBoundingClientRect().left - capsule.getBoundingClientRect().left;
    const seen = [read()];
    window.native.emit('pill-hover', true);
    for (let i = 0; i < 70; i++) {
      await new Promise(done => requestAnimationFrame(done));
      seen.push(read());
    }
    return seen;
  });
  // The sign is held inside the capsule's side, so words that ran ahead of it would touch it.
  expect(Math.max(...gaps) - Math.min(...gaps)).toBeLessThan(2);
  expect((await pill.box()).height).toBeGreaterThan(50);
});

test('takes clicks only where the capsule rests, tied to the state on screen', async ({ page, session }) => {
  const pill = await openPill(page, session);
  await pill.send({ state: 'recording' });
  await expect(pill.stage).toHaveAttribute('data-state', 'recording');
  await expect.poll(async () => (await pill.calls('set_pill_interactive')).at(-1)).toEqual({ interactive: false, expectedState: 'recording' });
  await pill.send({ state: 'cancelled' });
  const box = await settle(pill);
  const rect = (await pill.calls('set_pill_hit_rect')).at(-1);
  for (const key of ['x', 'y', 'width', 'height']) expect(Math.abs(rect[key] - box[key])).toBeLessThan(1);
  expect((await pill.calls('set_pill_interactive')).at(-1)).toEqual({ interactive: true, expectedState: 'cancelled' });
});

test('Done leaves on its own and cannot be pointed at', async ({ page, session }) => {
  const pill = await openPill(page, session);
  await pill.send({ state: 'done' });
  await expect(pill.stage).toHaveAttribute('data-state', 'done');
  await expect(page.locator('.pill.live')).toHaveCount(0);
  await expect(pill.stage).toHaveAttribute('data-state', 'idle');
  expect(await pill.calls('hide_dictation_pill')).toEqual([{ expectedState: 'done' }]);
});

test('names the working states for a new user', async ({ page, session }) => {
  const pill = await openPill(page, session, { runs: 0 });
  await pill.send({ state: 'recording' });
  await expect(pill.stage).toHaveAttribute('data-state', 'recording');
  await pill.send({ state: 'processing', stage: 'transcribing' });
  await expect(page.getByRole('status')).toHaveText('Transcribing');
  await pill.send({ stage: 'cleaning' });
  await expect(page.getByRole('status')).toHaveText('Cleaning up');
});

test('a loading model closes a ring, says which model, and never finishes on its own', async ({ page, session }) => {
  const pill = await openPill(page, session);
  /** How many of the ring's twelve pieces are lit, read from the pixels. */
  const lit = () => page.locator('canvas').evaluate((canvas) => {
    const box = document.querySelector('.pill').getBoundingClientRect();
    const k = canvas.width / 400;
    const paint = canvas.getContext('2d');
    const at = (x, y) => paint.getImageData(Math.round(x * k), Math.round(y * k), 1, 1).data;
    const body = at(box.x + 16, box.y + 16);
    let count = 0;
    for (let i = 0; i < 12; i++) {
      const angle = ((i + 0.5) * Math.PI) / 6;
      const ink = at(box.x + 16 + Math.cos(angle) * 6.2, box.y + 16 + Math.sin(angle) * 6.2);
      if (Math.abs(ink[0] - body[0]) > 120) count++;
    }
    return count;
  });
  await page.evaluate(() => localStorage.setItem('verenu:pill-load-ms', '{"speech":1300,"cleanup":700}'));
  await pill.send({ state: 'processing', stage: 'transcribing' });
  await pill.send({ state: 'loading_local_model' });
  await expect(page.getByRole('status')).toHaveText('');
  await expect(page.getByRole('status')).toHaveText('Loading speech model');
  await page.waitForTimeout(4500);
  // The last piece keeps pulsing, so it counts in some frames. All twelve would mean it is done.
  for (let i = 0; i < 8; i++) {
    expect([10, 11]).toContain(await lit());
    await page.waitForTimeout(150);
  }
  await pill.send({ state: 'processing' });
  await expect(page.getByRole('status')).toHaveText('Transcribing');
  await pill.send({ stage: 'cleaning' });
  await pill.send({ state: 'loading_local_model' });
  await expect(page.getByRole('status')).toHaveText('Loading cleanup model');
});

test('a load that was quick last time passes without words', async ({ page, session }) => {
  const pill = await openPill(page, session);
  await page.evaluate(() => localStorage.setItem('verenu:pill-load-ms', '{"speech":700}'));
  await pill.send({ state: 'processing', stage: 'transcribing' });
  await pill.send({ state: 'loading_local_model' });
  await page.waitForTimeout(700);
  await expect(page.getByRole('status')).toHaveText('');
  expect((await pill.box()).width).toBeLessThan(40);
  await expect(page.getByRole('status')).toHaveText('Loading speech model');
});

test.describe('with reduced motion', () => {
  test.use({ reducedMotion: 'reduce' });
  test('changes size only while nothing is visible', async ({ page, session }) => {
    const pill = await openPill(page, session);
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await pill.send({ state: 'recording' });
    await expect(pill.stage).toHaveAttribute('data-state', 'recording');
    await page.waitForTimeout(400);
    const seen = page.evaluate(async () => {
      const sizes = new Set();
      const end = performance.now() + 700;
      while (performance.now() < end) {
        await new Promise(requestAnimationFrame);
        const box = document.querySelector('.pill').getBoundingClientRect();
        if (Number(document.querySelector('.stage').style.opacity) > 0.1) sizes.add(`${Math.round(box.width)}x${Math.round(box.height)}`);
      }
      return [...sizes];
    });
    await pill.send({ state: 'error', message: 'Connection failed' });
    expect(await seen).toHaveLength(2);
  });

  test('an open card fades out once and comes back closed on another edge', async ({ page, session }) => {
    const pill = await openPill(page, session);
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await pill.send({ state: 'handsfree' });
    await settle(pill);
    await page.evaluate(() => window.native.emit('pill-hover', true));
    await expect.poll(async () => (await pill.box()).height).toBeGreaterThan(60);
    await settle(pill);
    const blinks = await page.evaluate(async () => {
      let count = 0;
      let visible = true;
      window.native.send({ edge: 'left' });
      setTimeout(() => window.native.emit('pill-hover', false), 150);
      const end = performance.now() + 1400;
      while (performance.now() < end) {
        await new Promise(requestAnimationFrame);
        const now = Number(document.querySelector('.stage').style.opacity) > 0.5;
        if (visible && !now) count++;
        visible = now;
      }
      return visible ? count : -1;
    });
    expect(blinks).toBe(1);
    const box = await pill.box();
    expect([box.width, box.height]).toEqual([32, 126]);
  });

  test('keeps the capsule on screen when only the mark inside changes', async ({ page, session }) => {
    const pill = await openPill(page, session);
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await pill.send({ state: 'processing', stage: 'transcribing' });
    await expect(pill.stage).toHaveAttribute('data-state', 'transcribing');
    await page.waitForTimeout(500);
    const faintest = page.evaluate(async () => {
      let least = 1;
      const end = performance.now() + 700;
      while (performance.now() < end) {
        await new Promise(requestAnimationFrame);
        least = Math.min(least, Number(document.querySelector('.stage').style.opacity));
      }
      return least;
    });
    await pill.send({ stage: 'cleaning' });
    expect(await faintest).toBeGreaterThan(0.95);
    await expect(pill.stage).toHaveAttribute('data-state', 'cleaning');
  });
});
