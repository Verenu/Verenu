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
  // The page saves settings it had to tidy up while it loads, and its controls work after that.
  await expect(page.locator('.models-body:not(.hydrating)')).toBeVisible();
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
    // The endpoint has an address on this computer, but it may pass on what it gets.
    await expect(status).toContainText(`Your voice goes to ${provider.name}`);
    await expect(status).not.toContainText(/stays on this computer|private|offline/);
    await expect(status).toContainText(`Switched to ${provider.name}.`);
    await expect(row).toContainText('In use');

    const levels = page.getByRole('radiogroup', { name: 'Speed or quality' });
    await levels.getByRole('radio', { name: 'Quality', exact: true }).click();
    await expect.poll(async () => (await saved()).dual_transcription_enabled).toBe(true);
    await expect(levels.getByRole('radio', { name: 'Quality', exact: true })).toBeChecked();
    await openModels(page);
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

test('the two steps are on the page in order, and More options remembers that it is open', async ({ page, session }, testInfo) => {
  const before = await session.invoke('get_all_settings');
  try {
    await session.invoke('save_setting', { key: 'advanced_model_ui', value: false });
    await openModels(page);
    const transcription = page.locator('[data-setting-target="models-transcription"]');
    const cleanup = page.locator('[data-setting-target="models-cleanup"]');
    const compare = page.getByRole('switch', { name: 'Compare two speech models' });
    await expect(compare).toHaveCount(0);
    await expect(transcription.locator('.label')).toContainText('Speech model');
    await expect(cleanup.locator('.label')).toContainText('Cleanup model');
    await expect(transcription.getByRole('button', { name: 'Change model' })).toBeVisible();
    await expect(transcription.getByRole('button', { name: 'Add backup' })).toBeVisible();
    await expect(cleanup.getByRole('button', { name: /Edit prompt/ })).toBeVisible();
    // One row under the other, speech first.
    await expect.poll(async () => {
      const [first, second] = [await transcription.boundingBox(), await cleanup.boundingBox()];
      return second.y > first.y + first.height - 1;
    }).toBe(true);
    await page.getByRole('button', { name: 'More options', exact: true }).click();
    await expect.poll(async () => (await session.invoke('get_all_settings')).advanced_model_ui).toBe(true);
    await expect(compare).toBeVisible();
    await openModels(page);
    await expect(compare).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)).toBe(false);
    await page.screenshot({ path: testInfo.outputPath('models-more-options.png') });
  } finally {
    for (const key of keys) await session.invoke('save_setting', { key, value: before[key] ?? defaults[key] ?? null });
  }
});

// Every key, provider call and failure here is made up in the page. Model choices are saved by the real backend.
async function fakeKeys(page, keyed, { downloaded = null } = {}) {
  // `downloaded` lists the on-device models that count as here. Without it the real answer is used.
  const state = { keyed: new Set(keyed), failSaves: false, downloaded: downloaded && new Set(downloaded), benchmarks: [], validating: null, saving: null, downloading: null };
  // An unanswered request would go on to the real backend at the end, and a real download with it.
  page.heldReplies = [];
  await page.route('**/__verenu_dev/invoke', async route => {
    const { command, args } = route.request().postDataJSON();
    const reply = body => route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(body) });
    if (command === 'get_api_key_status') return reply(Object.fromEntries(['groq', 'openai', 'google', 'assemblyai', 'openrouter', 'xai'].map(id => [id, state.keyed.has(id)])));
    if (command === 'validate_api_key') { await state.validating; return reply({ status: 'valid', message: '' }); }
    if (command === 'save_api_key') { state.keyed.add(args.provider); return reply(null); }
    if (command === 'get_provider_model_catalog') return route.fulfill({ status: 500, contentType: 'application/json', body: JSON.stringify({ error: 'offline test' }) });
    if (command === 'benchmark_local_models') { state.benchmarks.push(args); return reply({ initial_ms: 1000, warm_ms: 500, cleanup_ms: null, initially_loaded: false }); }
    if (state.downloaded && (command === 'list_local_stt_models' || command === 'list_local_llm_models')) {
      const response = await route.fetch();
      return route.fulfill({ response, json: (await response.json()).map(model => ({ ...model, is_downloaded: state.downloaded.has(model.id), is_downloading: false })) });
    }
    if (state.downloaded && command === 'get_local_llm_runtime_info') {
      const response = await route.fetch();
      return route.fulfill({ response, json: { ...await response.json(), installed: true } });
    }
    if (command === 'download_local_stt_model' || command === 'download_local_llm_model') { await state.downloading; state.downloaded?.add(args.modelId); return reply(null); }
    if (command === 'save_model_settings_if_unchanged' && state.saving) { const { wait, fail } = state.saving; state.saving = null; await wait; if (fail) return route.fulfill({ status: 500, contentType: 'application/json', body: JSON.stringify({ error: 'disk full' }) }); }
    if (command === 'save_model_settings_if_unchanged' && state.failSaves) return route.fulfill({ status: 500, contentType: 'application/json', body: JSON.stringify({ error: 'disk full' }) });
    return route.fallback();
  });
  return state;
}

async function restore(page, session, before) {
  for (const { release } of page.heldReplies ?? []) release();
  // The page may still be refreshing its model lists. Those replies no longer matter.
  await page.unrouteAll({ behavior: 'ignoreErrors' });
  for (const key of keys) await session.invoke('save_setting', { key, value: before[key] ?? defaults[key] ?? null });
}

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
    await row.getByRole('button', { name: 'Connect OpenAI', exact: true }).click();
    await row.getByLabel('OpenAI API key', { exact: true }).fill('not-a-real-key');
    await row.getByRole('button', { name: 'Connect and use OpenAI', exact: true }).click();
    await expect.poll(saved).toMatch(/^openai\//);
    await expect(row).toContainText('In use');
  } finally { await restore(page, session, before); }
});

test('the page tells a chosen model from the backup that answers, and keeps the two backup orders apart', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const speech = page.locator('[data-setting-target="models-transcription"]');
  const backups = page.locator('[data-setting-target="models-backups"]');
  try {
    for (const [key, value] of Object.entries({
      custom_providers: [], transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: ['openai/gpt-transcribe'],
      cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_fallback_models: ['google/gemini-3.5-flash-lite'], cleanup_enabled: true, dual_transcription_enabled: false, model_selection_mode: 'manual',
    })) await session.invoke('save_setting', { key, value });
    await fakeKeys(page, ['groq', 'openai', 'google']);
    await openModels(page);
    await expect(speech).not.toContainText('Not in use');
    await expect(backups).toContainText('Speech: OpenAI. Cleanup: Gemini.');
    await backups.getByRole('button', { name: 'Change', exact: true }).click();
    // Never on Remove, where one more Enter would drop the backup.
    await expect(speech.getByRole('list', { name: 'Backups, in order' })).toBeFocused();

    // Gemini only backs up cleanup, so without Groq nothing turns speech into text.
    await session.invoke('save_setting', { key: 'transcription_fallback_models', value: [] });
    await openModels(page);
    await expect(backups).toContainText('Cleanup: Gemini');
    const groq = page.locator('[data-setting-target="api-key-groq"]');
    await groq.locator('.hit').click();
    await groq.getByRole('button', { name: 'Remove Groq', exact: true }).click();
    await expect(page.getByRole('dialog')).toContainText('it stops working until');
    await page.keyboard.press('Escape');
    // The speech service can back up a cleanup that runs somewhere else.
    await session.invoke('save_setting', { key: 'cleanup_default_model', value: 'openai/gpt-6-luna' });
    await session.invoke('save_setting', { key: 'cleanup_fallback_models', value: ['groq/qwen/qwen3.8-27b'] });
    await openModels(page);
    await expect(backups).toContainText('Cleanup: Groq');

    for (const [key, value] of Object.entries({
      transcription_fallback_models: ['openai/gpt-transcribe'], cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_fallback_models: [],
    })) await session.invoke('save_setting', { key, value });
    // Speech has a backup, cleanup does not.
    await fakeKeys(page, ['groq', 'openai']);
    await openModels(page);
    await groq.locator('.hit').click();
    await groq.getByRole('button', { name: 'Remove Groq', exact: true }).click();
    await expect(page.getByRole('dialog')).toContainText('moves to your backup, and your text is not tidied up,');
    await page.keyboard.press('Escape');
    // A backup without a key cannot take over.
    await fakeKeys(page, ['groq']);
    await openModels(page);
    await expect(backups).toContainText('None');

    await fakeKeys(page, ['openai']);
    await openModels(page);
    await expect(speech.locator('.label')).toContainText('Not in use');
    await expect(speech.locator('.fallback-chip-item')).toContainText('In use');
    await expect(page.getByTestId('dictation-status')).toContainText('Your voice goes to OpenAI.');
    await expect(page.getByTestId('dictation-status')).toContainText('Cleanup is not working.');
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

/** A promise and the function that ends it, for a reply the test holds back. */
function held(page) {
  let release;
  const wait = new Promise(resolve => { release = resolve; });
  page.heldReplies.push({ release });
  return { wait, release };
}
const base = { custom_providers: [], transcription_fallback_models: [], cleanup_fallback_models: [], dual_transcription_enabled: false, cleanup_enabled: true, model_selection_mode: 'manual', advanced_model_ui: false };
async function setup(session, values) {
  for (const [key, value] of Object.entries({ ...base, ...values })) await session.invoke('save_setting', { key, value });
}

test('the page never says your voice stays here while a compared cloud model can hear it', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    // Dictation skips the missing model in the middle, so OpenAI is the second one that listens.
    await setup(session, { transcription_default_model: 'local/parakeet-v3', transcription_fallback_models: ['local/cohere', 'openai/gpt-transcribe'], dual_transcription_enabled: true, cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq', 'openai'], { downloaded: ['parakeet-v3'] });
    await openModels(page);
    await expect(page.getByTestId('dictation-status')).toContainText('Your voice goes to OpenAI. The text goes to Groq.');
    await expect(page.getByTestId('dictation-status')).not.toContainText('Your voice stays');
  } finally { await restore(page, session, before); }
});

test('"Connect and use" also switches speech to a service that only did cleanup', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'openai/gpt-6-luna' });
    await fakeKeys(page, []);
    await openModels(page);
    const row = page.locator('[data-setting-target="api-key-openai"]');
    await row.locator('.hit').click();
    await row.getByLabel('OpenAI API key', { exact: true }).fill('not-a-real-key');
    await row.getByRole('button', { name: 'Connect and use OpenAI', exact: true }).click();
    await expect.poll(async () => (await session.invoke('get_all_settings')).transcription_default_model).toMatch(/^openai\//);
  } finally { await restore(page, session, before); }
});

test('a key that takes long to check does not replace a newer choice', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => (await session.invoke('get_all_settings')).transcription_default_model;
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    const state = await fakeKeys(page, ['google']);
    const check = held(page);
    state.validating = check.wait;
    await openModels(page);
    const row = page.locator('[data-setting-target="api-key-openai"]');
    await row.getByRole('button', { name: 'Connect OpenAI', exact: true }).click();
    await row.getByLabel('OpenAI API key', { exact: true }).fill('not-a-real-key');
    await row.getByRole('button', { name: 'Connect and use OpenAI', exact: true }).click();
    await page.getByRole('button', { name: 'Use Gemini', exact: true }).first().click();
    await expect.poll(saved).toMatch(/^google\//);
    check.release();
    await expect.poll(() => state.keyed.has('openai')).toBe(true);
    await expect(row.getByRole('button', { name: 'Use OpenAI', exact: true }).first()).toBeVisible();
    await page.waitForTimeout(500);
    expect(await saved()).toMatch(/^google\//);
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
    await openai.locator('.hit').click();
    await openai.getByRole('button', { name: 'Stop using as backup', exact: true }).click();
    await expect.poll(async () => (await saved()).transcription_fallback_models).toEqual([]);
    download.release();
    await expect.poll(saved).toEqual({ transcription_default_model: chosen.transcription_default_model, transcription_fallback_models: ['local/parakeet-v3'], cleanup_fallback_models: ['local/qwen2.5-1.5b-instruct'] });
  } finally { await restore(page, session, before); }
});

test('the comparison switch shows what the last save really stored', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b', advanced_model_ui: true });
    const state = await fakeKeys(page, ['groq', 'openai']);
    await openModels(page);
    const compare = page.getByRole('switch', { name: 'Compare two speech models', exact: true });
    await expect(compare).not.toBeChecked();
    const first = held(page);
    state.saving = { wait: first.wait, fail: true };
    await compare.click();
    await page.locator('[data-setting-target="models-backups"]').getByRole('button', { name: 'Use OpenAI as a backup', exact: true }).click();
    first.release();
    await expect.poll(async () => { const all = await session.invoke('get_all_settings'); return [all.dual_transcription_enabled, all.transcription_fallback_models.length]; }).toEqual([true, 1]);
    await expect(compare).toBeChecked();
    // On its own, a failed save puts the switch back.
    state.failSaves = true;
    await compare.click();
    await expect(page.getByTestId('dictation-status')).toContainText('Could not save this choice');
    await expect(compare).toBeChecked();
  } finally { await restore(page, session, before); }
});

test('a speed test leaves cleanup out when cleanup is off', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_enabled: false });
    const state = await fakeKeys(page, ['groq'], { downloaded: ['parakeet-v3'] });
    await openModels(page);
    await page.locator('[data-setting-target="model-presets"] .hit').click();
    await page.getByRole('button', { name: 'Test the speed of Fastest', exact: true }).click();
    await expect.poll(() => state.benchmarks).toEqual([{ speechModel: 'parakeet-v3', cleanupModel: null }]);
  } finally { await restore(page, session, before); }
});

test('when two keys are being checked, the service asked for last is used', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => (await session.invoke('get_all_settings')).transcription_default_model;
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    const state = await fakeKeys(page, []);
    await openModels(page);
    const connect = async (id, name) => {
      const check = held(page);
      state.validating = check.wait;
      const row = page.locator(`[data-setting-target="api-key-${id}"]`);
      await row.getByRole('button', { name: `Connect ${name}`, exact: true }).click();
      await row.getByLabel(`${name} API key`, { exact: true }).fill('not-a-real-key');
      const asked = page.waitForRequest(request => request.url().includes('/__verenu_dev/invoke') && request.postDataJSON()?.command === 'validate_api_key');
      await row.getByRole('button', { name: `Connect and use ${name}`, exact: true }).click();
      await asked;
      return check;
    };
    const openai = await connect('openai', 'OpenAI');
    const gemini = await connect('google', 'Gemini');
    openai.release();
    await expect.poll(saved).toMatch(/^openai\//);
    gemini.release();
    await expect.poll(saved).toMatch(/^google\//);
  } finally { await restore(page, session, before); }
});

test('picking the fastest service keeps the exact models, and the page names everyone who may read the text', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const chosen = {
    transcription_default_model: 'groq/whisper-large-v3', transcription_fallback_models: ['openai/gpt-transcribe'],
    cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_fallback_models: ['google/gemini-3.5-flash-lite'],
  };
  const saved = async () => {
    const all = await session.invoke('get_all_settings');
    return { mode: all.model_selection_mode, ...Object.fromEntries(Object.keys(chosen).map(key => [key, all[key]])) };
  };
  try {
    await setup(session, { ...chosen, advanced_model_ui: true });
    await fakeKeys(page, ['groq', 'openai', 'google', 'xai']);
    await openModels(page);
    const fastest = page.getByRole('switch', { name: 'Pick the fastest service', exact: true });
    await expect(fastest).not.toBeChecked();
    await fastest.click();
    await expect.poll(saved).toEqual({ mode: 'fastest', ...chosen });
    await expect(fastest).toBeChecked();
    await expect(page.getByTestId('dictation-status')).toContainText('Your voice goes to Groq or OpenAI. The text goes to Groq or Gemini.');
  } finally { await restore(page, session, before); }
});

for (const leave of ['another settings page', 'the app itself']) {
  test(`a download is still used after going to ${leave}`, async ({ page, session }) => {
    const before = await session.invoke('get_all_settings');
    const saved = async () => { const all = await session.invoke('get_all_settings'); return [all.transcription_default_model, all.transcription_fallback_models]; };
    try {
      await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
      const state = await fakeKeys(page, ['groq'], { downloaded: [] });
      const download = held(page);
      state.downloading = download.wait;
      await openModels(page);
      if (leave === 'the app itself') {
        await page.locator('[data-setting-target="model-presets"] .hit').click();
        await page.getByRole('button', { name: 'Download and use Fastest', exact: true }).click();
        await page.getByRole('button', { name: 'Back to app' }).click();
        await expect(page.locator('.settings-page')).toHaveCount(0);
      } else {
        await page.getByRole('switch', { name: 'Keep working offline', exact: true }).click();
        await page.locator('[data-debug-id="settings.text"]').click();
        await expect(page.locator('[data-setting-target="text-cleanup"]')).toBeVisible();
      }
      download.release();
      await expect.poll(saved).toEqual(leave === 'the app itself' ? ['local/parakeet-v3', []] : ['groq/whisper-large-v3-turbo', ['local/parakeet-v3']]);
    } finally { await restore(page, session, before); }
  });
}

test('coming back during a download shows it, and it is used when it ends', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    const state = await fakeKeys(page, ['groq'], { downloaded: [] });
    const download = held(page);
    state.downloading = download.wait;
    await openModels(page);
    const offline = page.getByRole('switch', { name: 'Keep working offline', exact: true });
    await offline.click();
    await page.locator('[data-debug-id="settings.text"]').click();
    await expect(page.locator('[data-setting-target="models-offline"]')).toHaveCount(0);
    await page.locator('[data-debug-id="settings.models"]').click();
    await expect(page.locator('[data-setting-target="models-offline"]')).toContainText('Downloading');
    await expect(offline).toBeChecked();
    download.release();
    await expect.poll(async () => (await session.invoke('get_all_settings')).transcription_fallback_models).toEqual(['local/parakeet-v3']);
    await expect(offline).toBeChecked();
  } finally { await restore(page, session, before); }
});

test('switching services, and undoing it, keeps the offline backup that is downloading', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => { const all = await session.invoke('get_all_settings'); return [all.transcription_default_model.split('/')[0], all.transcription_fallback_models.includes('local/parakeet-v3')]; };
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    const state = await fakeKeys(page, ['groq', 'openai'], { downloaded: [] });
    const download = held(page);
    state.downloading = download.wait;
    await openModels(page);
    const offline = page.getByRole('switch', { name: 'Keep working offline', exact: true });
    await offline.click();
    await page.locator('[data-setting-target="api-key-openai"]').getByRole('button', { name: 'Use OpenAI', exact: true }).click();
    await expect.poll(saved).toEqual(['openai', false]);
    await expect(offline).toBeChecked();
    await page.getByTestId('dictation-status').getByRole('button', { name: 'Undo', exact: true }).click();
    await expect.poll(saved).toEqual(['groq', false]);
    await expect(offline).toBeChecked();
    download.release();
    await expect.poll(saved).toEqual(['groq', true]);
  } finally { await restore(page, session, before); }
});

test('a cleanup service cannot be chosen while cleanup is off', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { custom_providers: [{ ...provider, supports_transcription: false, transcription_models: [] }], transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_enabled: false });
    await fakeKeys(page, ['groq']);
    await openModels(page);
    const row = page.locator(`[data-setting-target="api-key-${provider.id}"]`);
    await expect(row.getByRole('button', { name: `Use ${provider.name}`, exact: true })).toHaveCount(0);
    await row.locator('.hit').click();
    await expect(row.getByRole('button', { name: 'Use for cleanup', exact: true })).toHaveCount(0);
    await row.getByRole('button', { name: 'Open Text settings', exact: true }).click();
    await expect(page.locator('[data-setting-target="text-cleanup"]')).toBeVisible();
  } finally { await restore(page, session, before); }
});

test('Undo goes away once something else is changed', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq', 'openai', 'google']);
    await openModels(page);
    await page.getByRole('button', { name: 'Use OpenAI', exact: true }).click();
    const undo = page.getByTestId('dictation-status').getByRole('button', { name: 'Undo', exact: true });
    await expect(undo).toBeVisible();
    const gemini = page.locator('[data-setting-target="api-key-google"]');
    await gemini.locator('.hit').click();
    await gemini.getByRole('button', { name: 'Stop using as backup', exact: true }).click();
    await expect(undo).toHaveCount(0);
  } finally { await restore(page, session, before); }
});

test('Undo goes away when the models were changed from outside', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq', 'openai', 'google']);
    await openModels(page);
    await page.locator('[data-setting-target="api-key-openai"]').getByRole('button', { name: 'Use OpenAI', exact: true }).click();
    const undo = page.getByTestId('dictation-status').getByRole('button', { name: 'Undo', exact: true });
    await expect(undo).toBeVisible();
    await expect.poll(async () => (await session.invoke('get_all_settings')).transcription_default_model).toMatch(/^openai\//);
    await session.invoke('save_setting', { key: 'transcription_default_model', value: 'google/gemini-3.5-flash' });
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('verenu:agent-settings-changed', { detail: ['transcription_default_model'] })));
    await page.getByRole('button', { name: 'Reload model settings', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Reload model settings', exact: true })).toHaveCount(0);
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
