import { test, expect, androidPhone, openModels as open, phoneBack } from './fixtures.mjs';
import { defaults, fakeKeys, held, keys, provider, restore, setup } from './models.mjs';

/** The phone keeps its own Models page, where every service is a row that opens. */
test.use(androidPhone);

const rowOf = (page, id) => page.locator(`[data-setting-target="api-key-${id}"]`);
/** A service's choices are inside its row. */
async function openRow(page, id) {
  const hit = rowOf(page, id).locator('.hit');
  if (await hit.getAttribute('aria-expanded') !== 'true') await hit.click();
  return rowOf(page, id);
}
const use = async (page, id, name) => (await openRow(page, id)).getByRole('button', { name: `Use ${name}`, exact: true }).click();
const undoButton = page => page.getByTestId('dictation-status').getByRole('button', { name: 'Undo the change', exact: true });

async function openModels(page) {
  await page.reload();
  await open(page, { phone: true });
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
    await use(page, provider.id, provider.name);
    await expect.poll(async () => (await saved()).transcription_default_model).toContain(provider.id);
    // The endpoint has an address on this computer, but it may pass on what it gets.
    await expect(status).toContainText(`${provider.name} writes your words.`);
    await expect(status).not.toContainText(/stays on this computer|private|offline/);
    await expect(status).toContainText(`Switched to ${provider.name}.`);
    await expect(row).toContainText('In use');

    const levels = page.getByRole('radiogroup', { name: 'Speed or quality' });
    await levels.getByRole('radio', { name: 'Quality', exact: true }).click();
    await expect.poll(async () => (await saved()).dual_transcription_enabled).toBe(true);
    await expect(levels.getByRole('radio', { name: 'Quality', exact: true })).toBeChecked();
    await openModels(page);
    await openRow(page, provider.id);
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
    await use(page, provider.id, provider.name);
    await expect.poll(async () => (await session.invoke('get_all_settings')).transcription_default_model).toContain(provider.id);
    await undoButton(page).click();
    await expect.poll(async () => (await session.invoke('get_all_settings')).transcription_default_model).toBe('groq/whisper-large-v3-turbo');
  } finally {
    for (const key of keys) await session.invoke('save_setting', { key, value: before[key] ?? defaults[key] ?? null });
  }
});

test('"Connect and use" switches to that service once its key is saved', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => (await session.invoke('get_all_settings')).transcription_default_model;
  try {
    await session.invoke('save_setting', { key: 'custom_providers', value: [] });
    await session.invoke('save_setting', { key: 'transcription_default_model', value: 'groq/whisper-large-v3-turbo' });
    await session.invoke('save_setting', { key: 'transcription_fallback_models', value: [] });
    await session.invoke('save_setting', { key: 'cleanup_default_model', value: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, []);
    await openModels(page);
    const row = page.locator('[data-setting-target="api-key-openai"]');
    await openRow(page, 'openai');
    await row.getByLabel('OpenAI API key', { exact: true }).fill('not-a-real-key');
    await row.getByRole('button', { name: 'Connect and use OpenAI', exact: true }).click();
    await expect.poll(saved).toMatch(/^openai\//);
    await expect(row).toContainText('In use');
  } finally { await restore(page, session, before); }
});

test('retired OpenAI speech models are saved as gpt-transcribe', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const load = async (main, backups) => {
    for (const [key, value] of Object.entries({
      custom_providers: [], transcription_default_model: main, transcription_fallback_models: backups, dual_transcription_enabled: true, model_selection_mode: 'manual',
    })) await session.invoke('save_setting', { key, value });
    await openModels(page);
  };
  const saved = async () => {
    const all = await session.invoke('get_all_settings');
    return [all.transcription_default_model, all.transcription_fallback_models, all.dual_transcription_enabled];
  };
  try {
    await fakeKeys(page, ['groq', 'openai']);
    await load('openai/gpt-4o-transcribe', ['openai/gpt-4o-mini-transcribe-2025-12-15']);
    await expect.poll(saved).toEqual(['openai/gpt-transcribe', [], false]);
    await load('groq/whisper-large-v3', ['openai/whisper-1']);
    await expect.poll(saved).toEqual(['groq/whisper-large-v3', ['openai/gpt-transcribe'], true]);
    // Older settings name the provider and model separately.
    await session.invoke('save_setting', { key: 'transcription_provider', value: 'openai' });
    await session.invoke('save_setting', { key: 'transcription_model', value: 'whisper-1' });
    await load(null, []);
    await expect.poll(async () => (await saved())[0]).toBe('openai/gpt-transcribe');
    await session.invoke('save_setting', { key: 'transcription_provider', value: 'groq' });
    await session.invoke('save_setting', { key: 'transcription_model', value: 'whisper-large-v3' });
    await load(null, []);
    await expect.poll(async () => (await saved())[0]).toBe('groq/whisper-large-v3');
  } finally { await restore(page, session, before); }
});

test('fixing the order keeps the exact models and backups', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const chosen = {
    transcription_default_model: 'groq/whisper-large-v3', transcription_fallback_models: ['openai/gpt-transcribe', 'groq/whisper-large-v3-turbo'],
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
    await use(page, 'openai', 'OpenAI');
    await expect(page.getByTestId('dictation-status')).toContainText('Could not save this choice');
    await expect(groq).toContainText('In use');
    await expect(openai).not.toContainText('In use');
    state.failSaves = false;
    await use(page, 'openai', 'OpenAI');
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

test('choices made while the offline backup downloads are kept', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => {
    const { transcription_default_model, transcription_fallback_models, cleanup_fallback_models } = await session.invoke('get_all_settings');
    return { transcription_default_model, transcription_fallback_models, cleanup_fallback_models };
  };
  try {
    const chosen = { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' };
    await setup(session, { ...chosen, transcription_fallback_models: ['openai/gpt-transcribe'] });
    const state = await fakeKeys(page, ['groq', 'openai'], { downloaded: [] });
    const download = held(page);
    state.downloading = download.wait;
    await openModels(page);
    await page.getByRole('switch', { name: 'Keep working offline', exact: true }).click();
    const openai = page.locator('[data-setting-target="api-key-openai"]');
    await openRow(page, 'openai');
    await openai.getByRole('button', { name: 'Stop using as backup', exact: true }).click();
    await expect.poll(async () => (await saved()).transcription_fallback_models).toEqual([]);
    download.release();
    await expect.poll(saved).toEqual({ transcription_default_model: chosen.transcription_default_model, transcription_fallback_models: ['local/parakeet-v3'], cleanup_fallback_models: ['local/qwen2.5-1.5b-instruct'] });
  } finally { await restore(page, session, before); }
});

for (const leave of ['another settings page', 'the app itself']) {
  test(`a download is still used after going to ${leave}`, async ({ page, session }) => {
    const before = await session.invoke('get_all_settings');
    const saved = async () => { const all = await session.invoke('get_all_settings'); return [all.transcription_default_model, all.transcription_fallback_models]; };
    const app = leave === 'the app itself';
    try {
      await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
      const state = await fakeKeys(page, ['groq'], { downloaded: [] });
      const download = held(page);
      state.downloading = download.wait;
      await openModels(page);
      if (app) {
        await page.locator('[data-setting-target="model-presets"] .hit').click();
        await page.getByRole('button', { name: 'Download and use Fastest', exact: true }).click();
        await page.locator('.mobile-nav').getByRole('button', { name: 'Home', exact: true }).click();
      } else {
        await page.getByRole('switch', { name: 'Keep working offline', exact: true }).click();
        await phoneBack(page);
      }
      // The phone keeps its panes, so the page is only out of sight.
      await expect(page.locator('.pane.active .models-body')).toHaveCount(0);
      download.release();
      await expect.poll(saved).toEqual(app ? ['local/parakeet-v3', []] : ['groq/whisper-large-v3-turbo', ['local/parakeet-v3']]);
    } finally { await restore(page, session, before); }
  });
}

test('Undo goes away once something else is changed', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq', 'openai', 'google']);
    await openModels(page);
    await use(page, 'openai', 'OpenAI');
    const undo = undoButton(page);
    await expect(undo).toBeVisible();
    const gemini = page.locator('[data-setting-target="api-key-google"]');
    await openRow(page, 'google');
    await gemini.getByRole('button', { name: 'Stop using as backup', exact: true }).click();
    await expect(undo).toHaveCount(0);
  } finally { await restore(page, session, before); }
});

test('the fastest switch stays while only cleanup has services to pick from', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, {
      transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: ['openai/gpt-transcribe'],
      cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_fallback_models: ['google/gemini-3.5-flash-lite'], model_selection_mode: 'fastest', advanced_model_ui: true,
    });
    await fakeKeys(page, ['groq', 'google'], { downloaded: ['parakeet-v3'] });
    await openModels(page);
    const fastest = page.getByRole('switch', { name: 'Pick the fastest service', exact: true });
    await expect(fastest).toBeChecked();
    await fastest.click();
    await expect.poll(async () => (await session.invoke('get_all_settings')).model_selection_mode).toBe('manual');
    await expect(fastest).not.toBeChecked();
    // It also stays when speech runs here.
    await setup(session, {
      transcription_default_model: 'local/parakeet-v3', advanced_model_ui: true, model_selection_mode: 'fastest',
      cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_fallback_models: ['google/gemini-3.5-flash-lite'],
    });
    await openModels(page);
    await expect(fastest).toBeChecked();
    await fastest.click();
    await expect(fastest).not.toBeChecked();
  } finally { await restore(page, session, before); }
});
