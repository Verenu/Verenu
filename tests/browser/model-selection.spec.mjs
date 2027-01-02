import { test, expect, openModels, holdCommand, agentChanged, answerTo, openSettings } from './fixtures.mjs';

const syntheticProvider = {
  id: 'custom:12345678-1234-1234-1234-123456789012', name: 'Synthetic provider',
  protocol: 'openai', base_url: 'http://127.0.0.1:1/v1', requires_key: false,
  supports_transcription: true, supports_cleanup: true, auth_header: null,
  extra_headers: {}, body_overrides: null,
  transcription_models: ['synthetic-primary', 'synthetic-secondary'], cleanup_models: ['synthetic-cleanup'],
};

/** Picks the first speech model of the synthetic provider under Advanced options. */
async function pickSynthetic(page) {
  await page.getByRole('button', { name: /^Speech model:/ }).click();
  await page.getByRole('menuitemradio', { name: 'synthetic-primary', exact: true }).click();
}

/** A device with no working model shows its own alert on this page, so look for this one by its text. */
const modelsChanged = page => page.getByRole('alert').filter({ hasText: 'Model settings changed outside this screen' });

test('a delayed language choice preserves an agent change', async ({ page, session }) => {
  await session.save({ transcription_language: 'en' });
  await page.reload();
  await page.locator('[data-debug-id="nav.settings"]').click();
  const held = await holdCommand(page, 'save_setting_if_unchanged', 'transcription_language');
  await page.getByRole('button', { name: 'Spoken language' }).click();
  await page.getByRole('option', { name: 'French fr' }).click();
  await held.sent;
  await session.save({ transcription_language: 'de' });
  await agentChanged(page, 'transcription_language');
  const response = answerTo(page, 'save_setting_if_unchanged', 'transcription_language');
  held.release();
  await response;
  await expect.poll(() => session.setting('transcription_language')).toBe('de');
  await expect(page.getByText('Settings changed outside this screen.', { exact: false })).toBeVisible();
});

test('an older agent cleanup refresh cannot undo a user toggle', async ({ page, session }) => {
  await session.save({ cleanup_enabled: true });
  await page.reload();
  const pendingSettings = () => page.evaluate(async () => (await import('/src/lib/diagnostics.ts')).frontendIpcActivity.snapshot().find(metric => metric.command === 'get_setting')?.currently_running ?? 0);
  await expect.poll(pendingSettings).toBe(0);
  const held = await holdCommand(page, 'get_setting', 'cleanup_enabled', { answered: true, once: true });
  await agentChanged(page, 'cleanup_enabled');
  expect(await (await held.sent).json()).toBe(true);
  await openSettings(page, 'text');
  const toggle = page.locator('[data-setting-target="text-cleanup"] [role="switch"]');
  await expect(toggle).toHaveAttribute('aria-checked', 'true');
  await toggle.click();
  await page.getByRole('button', { name: 'Turn off' }).click();
  await expect.poll(() => session.setting('cleanup_enabled')).toBe(false);
  await held.release();
  await expect.poll(pendingSettings).toBe(0);
  await expect(toggle).toHaveAttribute('aria-checked', 'false');
});

test('a late Text settings load cannot restore old cleanup state', async ({ page, session }) => {
  await session.save({ cleanup_enabled: true });
  await page.reload();
  const held = await holdCommand(page, 'get_all_settings', null, { answered: true });
  await openSettings(page, 'text');
  await held.sent;
  await session.save({ cleanup_enabled: false });
  const refreshed = answerTo(page, 'get_setting', 'cleanup_enabled');
  await agentChanged(page, 'cleanup_enabled');
  await refreshed;
  held.release();
  await expect(page.locator('[data-setting-target="text-cleanup"] [role="switch"]')).toHaveAttribute('aria-checked', 'false');
  expect(await session.setting('cleanup_enabled')).toBe(false);
});

test('a late model save response cannot restore state after an agent change', async ({ page, session }) => {
  await session.save({ custom_providers: [syntheticProvider], transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_language: 'en', advanced_model_ui: true });
  await page.reload();
  await openModels(page);
  const held = await holdCommand(page, 'save_model_settings_if_unchanged', null, { answered: true });
  await pickSynthetic(page);
  await held.sent;
  await session.save({ transcription_default_model: 'local/parakeet-v2' });
  const refreshed = answerTo(page, 'get_effective_transcription_model');
  await agentChanged(page, 'transcription_default_model');
  await expect(modelsChanged(page)).toBeVisible();
  await refreshed;
  const completionRefresh = answerTo(page, 'get_effective_transcription_model');
  held.release();
  await completionRefresh;
  await page.locator('[data-debug-id="settings.general"]').click();
  await page.getByRole('button', { name: 'Spoken language' }).click();
  await expect(page.getByRole('option', { name: 'French fr' })).toHaveCount(0);
  expect(await session.setting('transcription_default_model')).toBe('local/parakeet-v2');
});

test('external model-related changes block preset writes until reload', async ({ page, session }) => {
  await session.save({ custom_providers: [syntheticProvider] });
  await page.reload();
  await openModels(page);
  await session.save({ cleanup_enabled: false });
  await agentChanged(page, 'cleanup_enabled');
  await expect(modelsChanged(page)).toBeVisible();
  await expect(page.locator(`[data-row="${syntheticProvider.id}"]`).locator('xpath=ancestor::*[@inert]')).toHaveCount(1);
  expect(await session.setting('cleanup_enabled')).toBe(false);
  await page.getByRole('button', { name: 'Reload model settings' }).click();
  await expect(modelsChanged(page)).toHaveCount(0);
  expect(await session.setting('cleanup_enabled')).toBe(false);
  for (const key of ['custom_providers', 'local_model_memory_policy']) {
    await agentChanged(page, key);
    await expect(modelsChanged(page)).toBeVisible();
    await page.getByRole('button', { name: 'Reload model settings' }).click();
    await expect(modelsChanged(page)).toHaveCount(0);
  }
});

test('agent model change updates language choices on the General screen', async ({ page, session }) => {
  await session.save({ transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_language: 'fr' });
  await page.reload();
  await page.locator('[data-debug-id="nav.settings"]').click();
  await expect(page.getByRole('button', { name: 'Spoken language' })).toContainText('French');
  await session.save({ transcription_default_model: 'local/parakeet-v2' });
  await agentChanged(page, 'transcription_default_model');
  await expect.poll(() => session.setting('transcription_language')).toBe('en');
  await page.getByRole('button', { name: 'Reload settings', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Spoken language' })).toContainText('English');
  await session.save({ transcription_model: 'groq/whisper-large-v3-turbo', transcription_default_model: null });
  await agentChanged(page, 'transcription_default_model', 'transcription_model');
  await page.getByRole('button', { name: 'Reload settings', exact: true }).click();
  await page.getByRole('button', { name: 'Spoken language' }).click();
  await expect(page.getByRole('option', { name: 'French fr' })).toBeVisible();
});

test('other settings remain protected until the user reloads after an external change', async ({ page, session }) => {
  await openSettings(page, 'privacy');
  const retention = page.getByRole('button', { name: 'Transcription history retention' });
  await expect(retention).toBeVisible();
  await session.save({ history_retention: '90 days' });
  await agentChanged(page, 'history_retention');
  await expect(page.getByRole('alert')).toContainText('Settings changed outside this screen');
  await expect(retention.locator('xpath=ancestor::*[@inert]')).toHaveCount(1);
  await page.getByRole('button', { name: 'Reload settings', exact: true }).click();
  await expect(page.getByRole('alert')).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Transcription history retention' })).toContainText('90 days');
});

test('comparing two speech models of one provider is still on after a reload', async ({ page, session }) => {
  const provider = syntheticProvider;
  const compare = page.getByRole('switch', { name: 'Compare two speech models', exact: true });
  await session.save({ custom_providers: [provider], transcription_default_model: `${provider.id}/synthetic-primary`, transcription_fallback_models: [`${provider.id}/synthetic-secondary`], advanced_model_ui: true });
  await page.reload();
  await openModels(page);
  await expect(page.locator(`[data-row="${provider.id}"]`)).toContainText('synthetic-primary');
  await compare.click();
  await expect.poll(async () => (await session.invoke('get_all_settings')).dual_transcription_enabled).toBe(true);
  const saved = await session.invoke('get_all_settings');
  expect([saved.transcription_default_model, ...saved.transcription_fallback_models].slice(0, 2)).toEqual([`${provider.id}/synthetic-primary`, `${provider.id}/synthetic-secondary`]);
  await page.reload();
  await openModels(page);
  await expect(compare).toBeChecked();
  await expect(page.locator(`[data-row="${provider.id}"]`)).toContainText('synthetic-primary + synthetic-secondary');
  expect((await session.invoke('get_all_settings')).transcription_default_model).toBe(saved.transcription_default_model);
  await page.screenshot({ path: test.info().outputPath('model-selection-compare.png') });
});
