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
    await expect(transcription.locator('.label')).toHaveText('Speech model');
    await expect(cleanup.locator('.label')).toHaveText('Cleanup model');
    await expect(transcription.getByRole('button', { name: 'Change model' })).toBeVisible();
    await expect(transcription.getByRole('button', { name: 'Add backup' })).toBeVisible();
    await expect(cleanup.getByRole('button', { name: /Edit prompt/ })).toBeVisible();
    // One row under the other, speech first.
    await expect.poll(async () => {
      const [first, second] = [await transcription.boundingBox(), await cleanup.boundingBox()];
      return second.y > first.y + first.height - 1;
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

// Every key, provider call and failure here is made up in the page. Model choices are saved by the real backend.
async function fakeKeys(page, keyed) {
  const state = { keyed: new Set(keyed), failSaves: false };
  await page.route('**/__verenu_dev/invoke', async route => {
    const { command, args } = route.request().postDataJSON();
    const reply = body => route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(body) });
    if (command === 'get_api_key_status') return reply(Object.fromEntries(['groq', 'openai', 'google', 'assemblyai', 'openrouter', 'xai'].map(id => [id, state.keyed.has(id)])));
    if (command === 'validate_api_key') return reply({ status: 'valid', message: '' });
    if (command === 'save_api_key') { state.keyed.add(args.provider); return reply(null); }
    if (command === 'get_provider_model_catalog') return route.fulfill({ status: 500, contentType: 'application/json', body: JSON.stringify({ error: 'offline test' }) });
    if (command === 'save_model_settings_if_unchanged' && state.failSaves) return route.fulfill({ status: 500, contentType: 'application/json', body: JSON.stringify({ error: 'disk full' }) });
    return route.fallback();
  });
  return state;
}

async function restore(page, session, before) {
  await page.unrouteAll({ behavior: 'wait' });
  for (const key of keys) await session.invoke('save_setting', { key, value: before[key] ?? defaults[key] ?? null });
}

test('"Connect and use" switches to that service once its key is saved', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => (await session.invoke('get_all_settings')).transcription_default_model;
  try {
    await session.invoke('save_setting', { key: 'custom_providers', value: [] });
    await session.invoke('save_setting', { key: 'transcription_default_model', value: 'groq/whisper-large-v3-turbo' });
    await session.invoke('save_setting', { key: 'transcription_fallback_models', value: [] });
    await fakeKeys(page, []);
    await openModels(page);
    const row = page.locator('[data-setting-target="api-key-openai"]');
    await row.getByRole('button', { name: 'Connect OpenAI', exact: true }).click();
    await row.getByLabel('OpenAI API key', { exact: true }).fill('not-a-real-key');
    await row.getByRole('button', { name: 'Connect and use OpenAI', exact: true }).click();
    await expect.poll(saved).toMatch(/^openai\//);
    await expect(row).toContainText('In use');
  } finally { await restore(page, session, before); }
});

test('fixing the order keeps the exact models and backups', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const chosen = {
    transcription_default_model: 'groq/whisper-large-v3', transcription_fallback_models: ['openai/gpt-4o-transcribe', 'groq/whisper-large-v3-turbo'],
    cleanup_default_model: 'openai/gpt-6-luna', cleanup_fallback_models: ['groq/qwen/qwen3.8-27b'],
  };
  const saved = async () => {
    const all = await session.invoke('get_all_settings');
    return { mode: all.model_selection_mode, ...Object.fromEntries(Object.keys(chosen).map(key => [key, all[key]])) };
  };
  try {
    for (const [key, value] of Object.entries({ custom_providers: [], ...chosen, dual_transcription_enabled: false, cleanup_enabled: true, model_selection_mode: 'fastest', advanced_model_ui: true })) await session.invoke('save_setting', { key, value });
    await fakeKeys(page, ['groq', 'openai']);
    await openModels(page);
    const fastest = page.getByRole('switch', { name: 'Pick the fastest service', exact: true });
    await expect(fastest).toBeChecked();
    await fastest.click();
    await expect.poll(saved).toEqual({ mode: 'manual', ...chosen });
    await expect(fastest).not.toBeChecked();
  } finally { await restore(page, session, before); }
});

test('a choice that could not be saved goes back and says so', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    for (const [key, value] of Object.entries({ custom_providers: [], transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: [], cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_fallback_models: [], cleanup_enabled: true, model_selection_mode: 'manual' })) await session.invoke('save_setting', { key, value });
    const state = await fakeKeys(page, ['groq', 'openai']);
    await openModels(page);
    const [groq, openai] = ['groq', 'openai'].map(id => page.locator(`[data-setting-target="api-key-${id}"]`));
    await expect(groq).toContainText('In use');
    state.failSaves = true;
    await openai.getByRole('button', { name: 'Use OpenAI', exact: true }).click();
    await expect(page.getByTestId('dictation-status')).toContainText('Could not save this choice');
    await expect(groq).toContainText('In use');
    await expect(openai).not.toContainText('In use');
    state.failSaves = false;
    await openai.getByRole('button', { name: 'Use OpenAI', exact: true }).click();
    await expect.poll(async () => (await session.invoke('get_all_settings')).transcription_default_model).toMatch(/^openai\//);
    await expect(page.getByTestId('dictation-status')).not.toContainText('Could not save');
  } finally { await restore(page, session, before); }
});

test('an on-device model that is not downloaded stays chosen, and the page offers to get it', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    const { id } = (await session.invoke('list_local_stt_models')).find(model => !model.is_downloaded && model.install_kind !== 'system_managed');
    for (const [key, value] of Object.entries({ custom_providers: [], transcription_default_model: `local/${id}`, transcription_fallback_models: ['groq/whisper-large-v3-turbo'], cleanup_enabled: false, model_selection_mode: 'manual' })) await session.invoke('save_setting', { key, value });
    await fakeKeys(page, ['groq']);
    await openModels(page);
    await expect(page.getByTestId('dictation-status').getByRole('button', { name: 'Download it', exact: true })).toBeVisible();
    await expect(page.getByTestId('dictation-status')).toContainText('For now, Groq does it instead.');
    // The page used to replace a missing model a moment after it opened.
    await page.waitForTimeout(1500);
    const after = await session.invoke('get_all_settings');
    expect([after.transcription_default_model, after.transcription_fallback_models]).toEqual([`local/${id}`, ['groq/whisper-large-v3-turbo']]);
  } finally { await restore(page, session, before); }
});
