import { test, expect } from './fixtures.mjs';

// Development sessions never pause the real player on this machine, so the page's copy of that setting is kept here.
async function keepPauseInPage(page, pauses) {
  const state = { pauses };
  await page.route('**/__verenu_dev/invoke', async route => {
    const { command, args } = route.request().postDataJSON();
    if (args?.key === 'pause_media_during_dictation' && command.startsWith('save_setting')) {
      state.pauses = args.value;
      return route.fulfill({ status: 200, contentType: 'application/json', body: 'null' });
    }
    if (command !== 'get_all_settings') return route.fallback();
    const response = await route.fetch();
    await route.fulfill({ response, json: { ...await response.json(), pause_media_during_dictation: state.pauses } });
  });
  return state;
}

async function openSound(page) {
  await page.reload();
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.advanced"]').click();
}

test('one choice covers keeping, pausing, lowering and muting other sound', async ({ page, session }, testInfo) => {
  test.skip(process.platform !== 'linux', 'Turning sound down is Linux only');
  const previous = await session.invoke('get_all_settings');
  try {
    await session.invoke('save_setting', { key: 'duck_target', value: 0 });
    const media = await keepPauseInPage(page, true);
    const saved = async () => {
      const { duck_target, mute_audio } = await session.invoke('get_all_settings');
      return { duck_target, mute_audio, pauses: media.pauses };
    };
    await openSound(page);
    const option = name => page.getByRole('radiogroup', { name: 'Other sound while dictating' }).getByRole('radio', { name, exact: true });
    const alsoPause = page.getByRole('switch', { name: 'Also pause music and videos', exact: true });
    await expect(option('Mute')).toBeChecked();
    await expect(alsoPause).toHaveAttribute('aria-checked', 'true');
    await page.getByRole('button', { name: 'About Also pause music and videos' }).focus();
    await expect(page.getByRole('tooltip')).toContainText('MPRIS');

    await option('Play').click();
    await expect.poll(saved).toEqual({ duck_target: 100, mute_audio: false, pauses: false });
    await expect(alsoPause).toHaveCount(0);

    await option('Pause').click();
    await expect.poll(saved).toEqual({ duck_target: 100, mute_audio: false, pauses: true });
    await openSound(page);
    await expect(option('Pause')).toBeChecked();

    await option('Mute').click();
    await expect.poll(saved).toEqual({ duck_target: 0, mute_audio: false, pauses: false });
    await option('Mute').scrollIntoViewIfNeeded();
    await page.screenshot({ path: testInfo.outputPath('other-sound.png'), animations: 'disabled' });
  } finally {
    await page.unrouteAll({ behavior: 'wait' });
    await session.invoke('save_setting', { key: 'duck_target', value: previous.duck_target ?? 100 });
  }
});

test('quick changes end on the last choice even when saving is slow', async ({ page, session }) => {
  test.skip(process.platform !== 'linux', 'Turning sound down is Linux only');
  const previous = await session.invoke('get_all_settings');
  try {
    await session.invoke('save_setting', { key: 'duck_target', value: 100 });
    const media = await keepPauseInPage(page, false);
    await page.route('**/__verenu_dev/invoke', async route => {
      if (route.request().postDataJSON().args?.key === 'duck_target') await new Promise(resolve => setTimeout(resolve, 600));
      return route.fallback();
    });
    await openSound(page);
    const option = name => page.getByRole('radiogroup', { name: 'Other sound while dictating' }).getByRole('radio', { name, exact: true });
    for (const name of ['Turn down', 'Pause', 'Play']) await option(name).click();
    await expect(option('Play')).toBeChecked();
    await page.waitForTimeout(2000);
    expect({ volume: (await session.invoke('get_all_settings')).duck_target, pauses: media.pauses }).toEqual({ volume: 100, pauses: false });
    await expect(option('Play')).toBeChecked();
  } finally {
    await page.unrouteAll({ behavior: 'wait' });
    await session.invoke('save_setting', { key: 'duck_target', value: previous.duck_target ?? 100 });
  }
});

test('a failed save does not undo a newer choice', async ({ page, session }) => {
  test.skip(process.platform !== 'linux', 'Turning sound down is Linux only');
  const previous = await session.invoke('get_all_settings');
  try {
    await session.invoke('save_setting', { key: 'duck_target', value: 100 });
    const media = await keepPauseInPage(page, false);
    let failed = 0;
    await page.route('**/__verenu_dev/invoke', async route => {
      if (route.request().postDataJSON().args?.key !== 'duck_target') return route.fallback();
      await new Promise(resolve => setTimeout(resolve, 600));
      failed += 1;
      return route.fulfill({ status: 500, contentType: 'application/json', body: JSON.stringify({ error: 'disk full' }) });
    });
    await openSound(page);
    const option = name => page.getByRole('radiogroup', { name: 'Other sound while dictating' }).getByRole('radio', { name, exact: true });
    await option('Turn down').click();
    await option('Pause').click();
    await expect.poll(() => failed).toBe(1);
    await expect.poll(() => media.pauses).toBe(true);
    await expect(option('Pause')).toBeChecked();
    await expect(page.getByText('Could not save this. Try again.')).toHaveCount(0);
  } finally {
    await page.unrouteAll({ behavior: 'wait' });
    await session.invoke('save_setting', { key: 'duck_target', value: previous.duck_target ?? 100 });
  }
});
