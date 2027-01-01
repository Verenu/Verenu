import { test, expect, keyProviders } from './fixtures.mjs';

// The setup steps themselves are covered by src/lib/setup and tests/integration. These need real saved settings.
const MODEL = 'groq/whisper-large-v3';
const KEYS = ['setup_complete', 'setup_progress', 'transcription_provider', 'transcription_default_model', 'cleanup_intensity', 'appearance_mode'];

async function openSetup(page, session, save) {
  const previous = Object.fromEntries(await Promise.all(KEYS.map(async key => [key, await session.invoke('get_setting', { key })])));
  await keyProviders(page, session, ['groq']);
  const values = { setup_complete: false, setup_progress: null, transcription_provider: 'groq', transcription_default_model: MODEL, appearance_mode: 'light' };
  for (const [key, value] of Object.entries(values)) await session.invoke('save_setting', { key, value });
  await page.route('**/__verenu_dev/invoke', async route => {
    const request = route.request().postDataJSON();
    // The browser bridge blocks the protected setup write, so the test answers it.
    if (request.command === 'save_model_settings_if_unchanged') return save(route, request);
    if (request.command === 'initialize_autostart' || (request.command === 'save_setting' && request.args.key === 'setup_complete')) {
      return route.fulfill({ status: 200, contentType: 'application/json', body: 'null' });
    }
    return route.fallback();
  });
  await page.reload();
  const setup = page.getByTestId('setup');
  // Setup ignores a click right after a screen change.
  const press = async name => {
    const button = setup.getByRole('button', { name });
    // The first screen waits for the app to load.
    await expect(button).toBeVisible({ timeout: 30_000 });
    await page.waitForTimeout(500);
    await button.click();
  };
  await press('Get started');
  return { setup, press, restore: async () => {
    await page.unrouteAll({ behavior: 'wait' });
    for (const key of KEYS) await session.invoke('save_setting', { key, value: previous[key] ?? { setup_complete: true, transcription_provider: 'groq', cleanup_intensity: 'medium', appearance_mode: 'system' }[key] ?? null });
    await page.reload();
  } };
}

test('setup keeps a speech model that already works, and a theme picked while it was open', async ({ page, session }) => {
  const writes = [];
  const { setup, press, restore } = await openSetup(page, session, (route, request) => {
    writes.push(request.args.values);
    return route.fulfill({ status: 200, contentType: 'application/json', body: 'null' });
  });
  try {
    await expect(setup.getByRole('heading', { name: 'Your speech model is ready.' })).toBeVisible();
    await press('Keep it');
    // The backend must accept how far setup got, or a restart begins at the first screen.
    await expect.poll(() => session.invoke('get_setting', { key: 'setup_progress' })).toMatchObject({ version: 3 });
    await press('Finish later');
    // This machine may have no microphone or shortcut, and then the last screen lists what is missing.
    await expect(page.getByTestId(/^setup-(ready|missing)$/)).toBeVisible();
    await session.invoke('save_setting', { key: 'appearance_mode', value: 'dark' });
    await page.evaluate(async () => (await import('/src/lib/tauri.ts')).emit('verenu:agent-settings-changed', ['appearance_mode']));
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
    await press(/^Open Verenu/);
    await expect(setup).toHaveCount(0);
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
    expect(writes.at(-1).transcription_default_model).toBe(MODEL);
  } finally { await restore(); }
});

test('setup offers to reload when settings changed somewhere else', async ({ page, session }) => {
  const { setup, press, restore } = await openSetup(page, session, route =>
    route.fulfill({ status: 409, contentType: 'application/json', body: JSON.stringify({ error: 'Settings changed while you were editing. Reload them before saving.' }) }));
  try {
    await press('Keep it');
    await press('Finish later');
    await press(/^Open Verenu/);
    await expect(setup.getByRole('alert')).toContainText('Settings changed outside setup');
    await setup.getByRole('button', { name: 'Reload setup' }).click();
    await expect(setup.getByRole('heading', { level: 1 })).toBeVisible();
  } finally { await restore(); }
});
