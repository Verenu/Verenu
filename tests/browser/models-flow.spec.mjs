import { test, expect } from './fixtures.mjs';

const provider = {
  id: 'custom:12345678-1234-1234-8234-1234567890f1', name: 'Flow test endpoint',
  protocol: 'openai', base_url: 'http://127.0.0.1:1/v1', requires_key: false,
  supports_transcription: true, supports_cleanup: true, auth_header: null,
  extra_headers: {}, body_overrides: null,
  transcription_models: ['flow-primary', 'flow-secondary'], cleanup_models: ['flow-cleanup'],
};
const keys = ['custom_providers', 'transcription_default_model', 'cleanup_default_model', 'transcription_fallback_models', 'cleanup_fallback_models', 'dual_transcription_enabled', 'cleanup_enabled', 'transcription_provider', 'cleanup_provider', 'transcription_model', 'cleanup_model', 'transcription_models_by_provider', 'cleanup_models_by_provider', 'model_selection_mode', 'advanced_model_ui'];
const defaults = { custom_providers: [], transcription_fallback_models: [], cleanup_fallback_models: [], dual_transcription_enabled: false, cleanup_enabled: true, transcription_provider: 'groq', cleanup_provider: 'groq', transcription_models_by_provider: {}, cleanup_models_by_provider: {}, model_selection_mode: 'manual', advanced_model_ui: false };

async function openModels(page) {
  await page.reload();
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.models"]').click();
}

test('choosing a service names it in the status line, and its level can change', async ({ page, session }, testInfo) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => (await session.invoke('get_all_settings'));
  try {
    await session.invoke('save_setting', { key: 'custom_providers', value: [provider] });
    await session.invoke('save_setting', { key: 'transcription_default_model', value: 'groq/whisper-large-v3-turbo' });
    await session.invoke('save_setting', { key: 'advanced_model_ui', value: false });
    await openModels(page);

    const status = page.getByTestId('dictation-status');
    const row = page.locator(`[data-setting-target="api-key-${provider.id}"]`);
    await row.getByRole('button', { name: `Use ${provider.name}`, exact: true }).click();
    await expect.poll(async () => (await saved()).transcription_default_model).toContain(provider.id);
    // The endpoint is on this computer, so the page may say the voice stays here.
    await expect(status).toContainText('Your voice stays on this computer');
    await expect(status).toContainText(`Switched to ${provider.name}.`);
    await expect(row).toContainText('In use');

    await row.locator('.hit').click();
    const levels = row.getByRole('radiogroup', { name: 'Speed or quality' });
    await levels.getByRole('radio', { name: 'Quality', exact: true }).click();
    await expect.poll(async () => (await saved()).dual_transcription_enabled).toBe(true);
    await expect(levels.getByRole('radio', { name: 'Quality', exact: true })).toBeChecked();
    await openModels(page);
    await row.locator('.hit').click();
    await expect(levels.getByRole('radio', { name: 'Quality', exact: true })).toBeChecked();
    await page.screenshot({ path: testInfo.outputPath('models-service.png') });
  } finally {
    for (const key of keys) await session.invoke('save_setting', { key, value: before[key] ?? defaults[key] ?? null });
  }
});

test('Undo puts the previous models back', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await session.invoke('save_setting', { key: 'custom_providers', value: [provider] });
    await session.invoke('save_setting', { key: 'transcription_default_model', value: 'groq/whisper-large-v3-turbo' });
    await openModels(page);
    await page.getByRole('button', { name: `Use ${provider.name}`, exact: true }).click();
    await expect.poll(async () => (await session.invoke('get_all_settings')).transcription_default_model).toContain(provider.id);
    await page.getByTestId('dictation-status').getByRole('button', { name: 'Undo', exact: true }).click();
    await expect.poll(async () => (await session.invoke('get_all_settings')).transcription_default_model).toBe('groq/whisper-large-v3-turbo');
  } finally {
    for (const key of keys) await session.invoke('save_setting', { key, value: before[key] ?? defaults[key] ?? null });
  }
});

test('More options shows the two steps in order and remembers that it is open', async ({ page, session }, testInfo) => {
  const before = await session.invoke('get_all_settings');
  try {
    await session.invoke('save_setting', { key: 'advanced_model_ui', value: false });
    await openModels(page);
    const transcription = page.locator('[data-setting-target="models-transcription"]');
    const cleanup = page.locator('[data-setting-target="models-cleanup"]');
    await expect(transcription).toHaveCount(0);
    await page.getByRole('button', { name: 'More options', exact: true }).click();
    await expect.poll(async () => (await session.invoke('get_all_settings')).advanced_model_ui).toBe(true);
    await expect(transcription.locator('.head-title')).toHaveText('Transcription');
    await expect(cleanup.locator('.head-title')).toHaveText('Cleanup');
    await expect(transcription.getByRole('button', { name: 'Change model' })).toBeVisible();
    await expect(transcription.getByRole('button', { name: 'Add fallback' })).toBeVisible();
    await expect(cleanup.getByRole('button', { name: /Edit prompt/ })).toBeVisible();
    // Side by side on desktop, stacked on a phone. Transcription always comes first.
    await expect.poll(async () => {
      const [first, second] = [await transcription.boundingBox(), await cleanup.boundingBox()];
      return testInfo.project.name === 'phone' ? second.y > first.y + first.height - 1 : second.x > first.x + first.width && Math.abs(second.y - first.y) < 2;
    }).toBe(true);
    await expect(page.getByRole('switch', { name: 'Compare two speech models' })).toBeVisible();
    await openModels(page);
    await expect(transcription).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)).toBe(false);
    await page.screenshot({ path: testInfo.outputPath('models-more-options.png') });
  } finally {
    for (const key of keys) await session.invoke('save_setting', { key, value: before[key] ?? defaults[key] ?? null });
  }
});
