import { test, expect, holdCommand, agentChanged } from './fixtures.mjs';
import { defaultMicGain } from '../../src/lib/components/settings/audioGain.ts';

async function openAudio(page) {
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.advanced"]:visible, button.settings-tab:visible').filter({ hasText: 'Microphone & sound' }).click();
  await expect(page.getByRole('slider', { name: 'Microphone gain', exact: true })).toBeVisible();
}

async function expectFullWidthAdvice(page) {
  const row = page.locator('[data-setting-target="audio-gain"]');
  const advice = row.getByRole('note');
  await expect(advice).toBeVisible();
  await advice.evaluate(async (element) => {
    const panel = element.closest('.row-callout') ?? element;
    await Promise.all(panel.getAnimations({ subtree: true })
      .map(animation => animation.finished.catch(() => {})));
  });
  // One reading, so a layout change between two cannot look like a misalignment.
  const { content, bounds } = await advice.evaluate(element => {
    const box = node => { const { x, width } = node.getBoundingClientRect(); return { x, width }; };
    const outer = element.closest('[data-setting-target="audio-gain"]');
    const style = getComputedStyle(outer), row = box(outer);
    const left = parseFloat(style.paddingLeft), right = parseFloat(style.paddingRight);
    return { content: { x: row.x + left, width: row.width - left - right }, bounds: box(element) };
  });
  expect(bounds.width, 'Advice has rendered bounds').toBeGreaterThan(0);
  expect(Math.abs(bounds.x - content.x), 'Warning aligns with the Audio content left edge').toBeLessThanOrEqual(1);
  expect(Math.abs(bounds.x + bounds.width - content.x - content.width), 'Warning fills the Audio content right edge').toBeLessThanOrEqual(1);
  expect(await advice.evaluate(element => element.scrollWidth <= element.clientWidth + 1), 'Advice wraps within its border').toBe(true);
  expect(bounds.x + bounds.width).toBeLessThanOrEqual(page.viewportSize().width);
}

test('microphone gain waits for saved settings before accepting input', async ({ page, session }) => {
  const initialNoiseReduction = await session.setting('noise_reduction');
  await session.save({ mic_gain: 2 });
  await page.locator('[data-debug-id="nav.settings"]').click();
  const held = await holdCommand(page, 'get_all_settings');
  await page.locator('[data-debug-id="settings.advanced"]:visible, button.settings-tab:visible').filter({ hasText: 'Microphone & sound' }).click();
  await held.sent;
  const gain = page.locator('input.gain-slider');
  await expect(gain).toBeDisabled();
  const noise = page.locator('button[role="switch"][aria-label="Noise reduction"]');
  const noiseState = await noise.getAttribute('aria-checked');
  const bounds = await noise.boundingBox();
  expect(bounds).not.toBeNull();
  await expect(page.locator('[data-audio-settings]')).toHaveAttribute('inert', '');
  await page.mouse.click(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2);
  await expect(noise).toHaveAttribute('aria-checked', noiseState);
  expect(await session.setting('noise_reduction')).toEqual(initialNoiseReduction);
  held.release();
  await expect(gain).toBeEnabled();
  await expect(gain).toHaveValue('2');
  await gain.fill('3');
  await expect.poll(() => session.setting('mic_gain')).toBe(3);
});

test('audio settings recover from a load failure without allowing edits during retry', async ({ page, session }) => {
  const initialNoiseReduction = await session.setting('noise_reduction');
  let failing = true;
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.route('**/__verenu_dev/invoke', route => failing && route.request().postDataJSON()?.command === 'get_all_settings'
    ? route.fulfill({ status: 500, contentType: 'application/json', body: JSON.stringify({ error: 'synthetic failure' }) }) : route.fallback());
  const audio = page.locator('[data-debug-id="settings.advanced"]:visible, button.settings-tab:visible').filter({ hasText: 'Microphone & sound' });
  await audio.click();
  await expect(page.locator('input.gain-slider')).toBeDisabled();
  await expect(page.getByRole('alert').filter({ hasText: 'Could not load sound settings' })).toBeVisible();
  const noise = page.locator('button[role="switch"][aria-label="Noise reduction"]');
  const noiseState = await noise.getAttribute('aria-checked');
  const bounds = await noise.boundingBox();
  expect(bounds).not.toBeNull();
  failing = false;
  const held = await holdCommand(page, 'get_all_settings', null, { answered: true });
  await page.getByRole('button', { name: 'Retry', exact: true }).click();
  await held.sent;
  await expect(page.locator('[data-audio-settings]')).toHaveAttribute('inert', '');
  await page.mouse.click(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2);
  await expect(noise).toHaveAttribute('aria-checked', noiseState);
  expect(await session.setting('noise_reduction')).toEqual(initialNoiseReduction);
  held.release();
  await expect(page.getByRole('slider', { name: 'Microphone gain', exact: true })).toBeEnabled();
  await expect(page.getByRole('alert').filter({ hasText: 'Could not load sound settings' })).toHaveCount(0);
});

test('a delayed gain save preserves a newer agent change', async ({ page, session }) => {
  await session.save({ mic_gain: 2 });
  await page.reload();
  await openAudio(page);
  const held = await holdCommand(page, 'save_setting_if_unchanged', 'mic_gain');
  const gain = page.getByRole('slider', { name: 'Microphone gain', exact: true });
  await gain.fill('3');
  await held.sent;
  await session.save({ mic_gain: 4 });
  await agentChanged(page, 'mic_gain');
  held.release();
  await expect.poll(() => session.setting('mic_gain')).toBe(4);
  await expect(page.getByRole('alert').filter({ hasText: 'Could not save microphone gain' })).toBeVisible();
});

test('high-gain advice fills the Audio content width for both noise reduction states', async ({ page, session }, testInfo) => {
  // Browser sessions run a desktop Rust worker, including the phone viewport.
  const initialGain = (await session.setting('mic_gain')) ?? defaultMicGain(false);
  await openAudio(page);
  const gain = page.getByRole('slider', { name: 'Microphone gain', exact: true });
  await expect(gain).toHaveValue(String(initialGain));
  await session.save({ mic_gain: 8, noise_reduction: false });
  await page.reload();
  await openAudio(page);
  await expect(gain).toHaveValue('8');
  await expect(page.getByRole('note')).toContainText('Turn on Noise reduction');
  await expectFullWidthAdvice(page);
  await page.screenshot({ path: testInfo.outputPath('audio-warning-noise-off.png') });

  await page.getByRole('switch', { name: 'Noise reduction', exact: true }).click();
  await expect(page.getByRole('note')).toContainText('Raise the input volume');
  await expectFullWidthAdvice(page);
  await page.screenshot({ path: testInfo.outputPath('audio-warning-noise-on.png') });
  await expect(gain).toHaveValue('8');

  await gain.focus();
  await page.keyboard.press('Home');
  await page.keyboard.press('Tab');
  await expect(gain).toHaveValue('1');
  await expect(page.getByRole('note')).toHaveCount(0);
  await expect.poll(() => session.setting('mic_gain')).toBe(1);
  await page.reload();
  await openAudio(page);
  await expect(gain).toHaveValue('1');
  await expect(page.getByRole('note')).toHaveCount(0);
});
