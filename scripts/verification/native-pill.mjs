import assert from 'node:assert/strict';

const pause = ms => new Promise(resolve => setTimeout(resolve, ms));

export async function verifyNativePill({ browser, invoke, directory, screenshot, waitForPillLoad }) {
  let firstShow = true;
  const show = async (state, message, context) => {
    await browser.command('POST', '/window', { handle: 'main' });
    await invoke('native_test_pill', { state, message, context });
    await browser.command('POST', '/window', { handle: 'pill' });
    if (firstShow && waitForPillLoad) await waitForPillLoad();
    firstShow = false;
    const deadline = Date.now() + 15_000;
    while (!await browser.execute(`return document.readyState === 'complete' && !!document.querySelector('.pill');`)) {
      assert.ok(Date.now() < deadline, 'Native pill document did not finish loading');
      await pause(100);
    }
    await pause(1000);
  };
  const layout = () => browser.execute(`
    const stage = document.querySelector('.stage');
    const pill = document.querySelector('.pill');
    return { state: stage?.dataset.state, shown: Number(stage?.style.opacity ?? 0), viewport: [innerWidth, innerHeight],
      capsule: pill ? pill.getBoundingClientRect().toJSON() : null,
      controls: [...document.querySelectorAll('.pill button:enabled')].map(b => b.getAttribute('aria-label')) };
  `);
  // The window is one fixed size; only the capsule inside it changes.
  const assertFit = box => {
    assert.ok(box.capsule, 'Visible native pill is missing');
    assert.ok(box.shown > 0.95, `Native pill is not visible: state=${box.state}, opacity=${box.shown}`);
    const { left, top, right, bottom } = box.capsule;
    assert.equal(box.viewport.join('x'), '400x200', 'Native pill window has the wrong size');
    assert.ok(left >= 0 && top >= 0 && right <= box.viewport[0] && bottom <= box.viewport[1], 'Native capsule is clipped');
  };
  const assertInput = async (state, enabled) => {
    const policy = await invoke('native_test_pill');
    assert.equal(policy.appIcon.windowClass, 'Verenu', 'Linux window class must match the desktop entry');
    assert.equal(policy.appIcon.matchesMain, true, 'Pill must have the same native app icon as the main window');
    assert.equal(policy.state, state);
    assert.equal(policy.interactive, enabled, `Incorrect native input policy for ${state}`);
    if (enabled) {
      const box = (await layout()).capsule;
      assert.ok(box, 'Interactive native pill is missing');
      assert.ok(policy.rect, 'Interactive capsule has no input rectangle');
      // The rectangle covers whole pixels, so each side may lie up to one outside the capsule.
      const [x, y, width, height] = policy.rect;
      for (const outside of [box.x - x, box.y - y, x + width - box.x - box.width, y + height - box.y - box.height]) {
        assert.ok(outside > -0.5 && outside < 1.5,
          `Native input rectangle does not follow the capsule for ${state}: rect=${JSON.stringify(policy.rect)}, capsule=${JSON.stringify([box.x, box.y, box.width, box.height])}`);
      }
    }
  };
  let verificationFailed = false;
  try {
    await show('handsfree', null, 'Everywhere');
    const handsfree = await layout(); assertFit(handsfree); await assertInput('handsfree', true);
    assert.deepEqual(handsfree.controls, ['Cancel', 'Confirm']);
    await screenshot(`${directory}/pill-handsfree.png`);
    await invoke('set_pill_interactive', { interactive: false, expectedState: 'recording' });
    await assertInput('handsfree', true);

    await show('recording', null, 'Everywhere'); assertFit(await layout());
    await invoke('set_pill_interactive', { interactive: true });
    await assertInput('recording', false);
    // While it works, the pill has a button only once it is opened.
    for (const state of ['processing', 'loading_local_model']) {
      await show(state, null, 'Everywhere'); assertFit(await layout()); await assertInput(state, false);
      await invoke('set_pill_interactive', { interactive: true, expectedState: state }); await assertInput(state, true);
    }
    await screenshot(`${directory}/pill-passive-loading.png`);

    await show('error', 'Synthetic connection error. Check your connection and try again. '.repeat(5));
    const error = await layout(); assertFit(error); await assertInput('error', true);
    assert.ok(error.capsule.width > handsfree.capsule.width, 'Error capsule did not grow to fit its words');
    assert.ok(error.capsule.height <= handsfree.capsule.height + 1, 'A long error must keep the shape of the pill and explain itself on hover');
    await screenshot(`${directory}/pill-error.png`);

    for (const state of ['cancelled', 'interrupted', 'paste_failed', 'copied', 'clipboard_warning']) {
      await show(state, 'Synthetic status'); assertFit(await layout()); await assertInput(state, true);
    }
    await show('muted', 'Synthetic device requested mute');
    const silenced = await layout(); assertFit(silenced); await assertInput('muted', true);
    assert.deepEqual(silenced.controls, ['Unmute this device']);
    assert.ok(silenced.capsule.width <= 34, 'A silenced device must only show its mark');
    await screenshot(`${directory}/pill-muted.png`);
    for (let i = 0; i < 3; i++) {
      await show('handsfree', null, 'Everywhere');
      await show('recording', null, 'Everywhere');
      await invoke('set_pill_interactive', { interactive: true, expectedState: 'handsfree' });
      await assertInput('recording', false);
      const recording = await layout(); assertFit(recording);
      assert.ok(recording.capsule.width < handsfree.capsule.width, 'Recording did not return to compact bounds');
    }
    await screenshot(`${directory}/pill-recording.png`);
    return ['pill-handsfree.png', 'pill-passive-loading.png', 'pill-error.png', 'pill-muted.png', 'pill-recording.png'].map(name => `${directory}/${name}`);
  } catch (error) {
    verificationFailed = true;
    await screenshot(`${directory}/pill-failure.png`).catch(() => {});
    const state = await browser.execute(`return {
      readyState: document.readyState,
      root: !!document.querySelector('#pill-root'),
      pill: !!document.querySelector('.pill'),
      bridge: !!window.__TAURI_INTERNALS__,
    };`).catch(() => null);
    if (state) console.error(`Native pill document: ${JSON.stringify(state)}`);
    throw error;
  } finally {
    try {
      await browser.command('POST', '/window', { handle: 'main' });
      await invoke('native_test_pill', { state: 'idle' });
    } catch (error) {
      if (!verificationFailed) throw error;
      console.error('Native pill cleanup failed:', error);
    }
  }
}
