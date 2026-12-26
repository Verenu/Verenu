import { test, expect } from './fixtures.mjs';

const KEYS = ['duck_target', 'pause_media_during_dictation'];

async function openSound(page) {
  await page.reload();
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.advanced"]').click();
}

test('one choice covers keeping, pausing, lowering and muting other sound', async ({ page, session }, testInfo) => {
  test.skip(process.platform !== 'linux', 'Turning sound down is Linux only');
  const previous = await session.invoke('get_all_settings');
  const saved = async () => {
    const { duck_target, mute_audio, pause_media_during_dictation } = await session.invoke('get_all_settings');
    return { duck_target, mute_audio, pause_media_during_dictation };
  };
  try {
    await session.invoke('save_setting', { key: 'duck_target', value: 0 });
    await session.invoke('save_setting', { key: 'pause_media_during_dictation', value: true });
    await openSound(page);
    const option = name => page.getByRole('radiogroup', { name: 'Other sound while dictating' }).getByRole('radio', { name, exact: true });
    const alsoPause = page.getByRole('switch', { name: 'Also pause music and videos', exact: true });
    await expect(option('Mute')).toBeChecked();
    await expect(alsoPause).toHaveAttribute('aria-checked', 'true');
    await page.getByRole('button', { name: 'About Also pause music and videos' }).focus();
    await expect(page.getByRole('tooltip')).toContainText('MPRIS');

    await option('Keep playing').click();
    await expect.poll(saved).toEqual({ duck_target: 100, mute_audio: false, pause_media_during_dictation: false });
    await expect(alsoPause).toHaveCount(0);

    await option('Pause').click();
    await expect.poll(saved).toEqual({ duck_target: 100, mute_audio: false, pause_media_during_dictation: true });
    await openSound(page);
    await expect(option('Pause')).toBeChecked();

    await option('Mute').click();
    await expect.poll(saved).toEqual({ duck_target: 0, mute_audio: false, pause_media_during_dictation: false });
    await option('Mute').scrollIntoViewIfNeeded();
    await page.screenshot({ path: testInfo.outputPath('other-sound.png'), animations: 'disabled' });
  } finally {
    for (const key of KEYS) await session.invoke('save_setting', { key, value: previous[key] ?? (key === 'duck_target' ? 100 : false) });
  }
});
