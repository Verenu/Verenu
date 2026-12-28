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

/** The two steps of a dictation, each in one row of the page. */
const speechStep = page => page.getByRole('region', { name: 'Speech', exact: true });
const cleanupStep = page => page.getByRole('region', { name: 'Cleanup', exact: true });
/** What just happened, said over the page. */
const notice = page => page.locator('.notices .notice');
const undoButton = page => notice(page).getByRole('button', { name: 'Undo', exact: true });

test('choosing a service names it in both steps, and its level can change', async ({ page, session }, testInfo) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => (await session.invoke('get_all_settings'));
  try {
    await session.invoke('save_setting', { key: 'custom_providers', value: [provider] });
    await session.invoke('save_setting', { key: 'transcription_default_model', value: 'groq/whisper-large-v3-turbo' });
    await session.invoke('save_setting', { key: 'advanced_model_ui', value: false });
    await openModels(page);

    const row = page.locator(`[data-setting-target="api-key-${provider.id}"]`);
    await row.getByRole('button', { name: `Use ${provider.name}`, exact: true }).click();
    await expect.poll(async () => (await saved()).transcription_default_model).toContain(provider.id);
    // The endpoint has an address on this computer, but it may pass on what it gets.
    await expect(speechStep(page)).toContainText(`Another app on this computer. Your voice goes to ${provider.name}.`);
    await expect(cleanupStep(page)).toContainText(`The text goes to ${provider.name}.`);
    await expect(speechStep(page)).not.toContainText(/stays here|private|offline/);
    await expect(notice(page)).toContainText(`Switched to ${provider.name}.`);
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
    await undoButton(page).click();
    await expect.poll(async () => (await session.invoke('get_all_settings')).transcription_default_model).toBe('groq/whisper-large-v3-turbo');
  } finally {
    for (const key of keys) await session.invoke('save_setting', { key, value: before[key] ?? defaults[key] ?? null });
  }
});

test('the two steps are on the page in order, and More options remembers that it is open', async ({ page, session }, testInfo) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq', 'openai']);
    await openModels(page);
    const [transcription, cleanup] = [speechStep(page), cleanupStep(page)];
    const compare = page.getByRole('switch', { name: 'Compare two speech models' });
    await expect(compare).toHaveCount(0);
    await expect(transcription).toContainText('Turns your voice into text');
    await expect(cleanup).toContainText('Then tidies the text up');
    await expect(transcription.getByRole('button', { name: 'Change the speech model. Now: Groq, Whisper Large v3 Turbo', exact: true })).toBeVisible();
    await expect(transcription.getByRole('button', { name: 'Add a backup for speech', exact: true })).toBeVisible();
    await expect(cleanup.getByRole('button', { name: /^Change the cleanup model/ })).toBeVisible();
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
  } finally { await restore(page, session, before); }
});

// Every key, provider call and failure here is made up in the page. Model choices are saved by the real backend.
async function fakeKeys(page, keyed, { downloaded = null } = {}) {
  // `downloaded` lists the on-device models that count as here. Without it the real answer is used.
  const state = { keyed: new Set(keyed), failSaves: false, downloaded: downloaded && new Set(downloaded), fetching: new Set(), benchmarks: [], validating: null, saving: null, downloading: null };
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
      return route.fulfill({ response, json: (await response.json()).map(model => ({ ...model, is_downloaded: state.downloaded.has(model.id), is_downloading: state.fetching.has(model.id) })) });
    }
    if (state.downloaded && command === 'get_local_llm_runtime_info') {
      const response = await route.fetch();
      return route.fulfill({ response, json: { ...await response.json(), installed: true } });
    }
    if (command === 'download_local_stt_model' || command === 'download_local_llm_model') {
      state.fetching.add(args.modelId);
      await state.downloading;
      state.fetching.delete(args.modelId);
      state.downloaded?.add(args.modelId);
      return reply(null);
    }
    if (state.downloaded && /^delete_local_(stt|llm)_model$/.test(command)) { state.downloaded.delete(args.modelId); return reply(null); }
    if (command === 'save_model_settings_if_unchanged' && state.saving) { const { wait, fail } = state.saving; state.saving = null; await wait; if (fail) return route.fulfill({ status: 500, contentType: 'application/json', body: JSON.stringify({ error: 'disk full' }) }); }
    if (command === 'save_model_settings_if_unchanged' && state.failSaves) return route.fulfill({ status: 500, contentType: 'application/json', body: JSON.stringify({ error: 'disk full' }) });
    return route.fallback();
  });
  return state;
}

async function restore(page, session, before) {
  for (const { release } of page.heldReplies ?? []) release();
  // The page may still be refreshing its model lists. Those replies no longer matter. A test that ran out of time has no page left, and the next one still needs its settings back.
  await page.unrouteAll({ behavior: 'ignoreErrors' }).catch(() => {});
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
  const [speech, cleanup] = [speechStep(page), cleanupStep(page)];
  try {
    for (const [key, value] of Object.entries({
      custom_providers: [], transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: ['openai/gpt-transcribe'],
      cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_fallback_models: ['google/gemini-3.5-flash-lite'], cleanup_enabled: true, dual_transcription_enabled: false, model_selection_mode: 'manual',
    })) await session.invoke('save_setting', { key, value });
    await fakeKeys(page, ['groq', 'openai', 'google']);
    await openModels(page);
    await expect(speech).not.toContainText('not connected');
    const dialog = page.getByRole('dialog');
    await speech.getByRole('button', { name: 'Speech: 1 backup', exact: true }).click();
    await expect(dialog.getByRole('listitem')).toHaveText([/OpenAI/]);
    // Never on Remove, where one more Enter would drop the backup.
    await expect(dialog.getByRole('list', { name: 'Backups, in order' })).toBeFocused();
    await dialog.getByRole('button', { name: 'Done', exact: true }).click();
    await cleanup.getByRole('button', { name: 'Cleanup: 1 backup', exact: true }).click();
    await expect(dialog.getByRole('listitem')).toHaveText([/Gemini/]);
    await dialog.getByRole('button', { name: 'Done', exact: true }).click();
    await expect(dialog).toHaveCount(0);

    // Gemini only backs up cleanup, so without Groq nothing turns speech into text.
    await session.invoke('save_setting', { key: 'transcription_fallback_models', value: [] });
    await openModels(page);
    await expect(speech.getByRole('button', { name: 'Add a backup for speech', exact: true })).toBeVisible();
    await expect(cleanup.getByRole('listitem')).toHaveText([/^Gemini/]);
    const groq = page.locator('[data-setting-target="api-key-groq"]');
    await groq.locator('.hit').click();
    await groq.getByRole('button', { name: 'Remove Groq', exact: true }).click();
    await expect(page.getByRole('dialog')).toContainText('it stops working until');
    await page.keyboard.press('Escape');
    // The speech service can back up a cleanup that runs somewhere else.
    await session.invoke('save_setting', { key: 'cleanup_default_model', value: 'openai/gpt-6-luna' });
    await session.invoke('save_setting', { key: 'cleanup_fallback_models', value: ['groq/qwen/qwen3.8-27b'] });
    await openModels(page);
    await expect(cleanup.getByRole('listitem')).toHaveText([/^Groq/]);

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
    await expect(speech.getByRole('button', { name: 'Speech: 1 backup, not ready', exact: true })).toBeVisible();

    await fakeKeys(page, ['openai']);
    await openModels(page);
    await expect(speech.getByRole('button', { name: 'Change the speech model. Now: Groq, Whisper Large v3 Turbo, not connected', exact: true })).toBeVisible();
    await expect(speech).toContainText('Your voice goes to OpenAI for now.');
    await expect(cleanup).toContainText('Skipped for now. Your words are typed as you said them.');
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
    await expect(notice(page)).toContainText('Could not save this choice');
    await expect(groq).toContainText('In use');
    await expect(openai).not.toContainText('In use');
    state.failSaves = false;
    await openai.getByRole('button', { name: 'Use OpenAI', exact: true }).click();
    await expect.poll(async () => (await session.invoke('get_all_settings')).transcription_default_model).toMatch(/^openai\//);
    await expect(notice(page)).toContainText('Switched to OpenAI.');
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
/** As if the last dictation failed on this service's key. */
const rejectKey = (page, provider) => page.evaluate(async (id) => {
  const url = performance.getEntriesByType('resource').map(entry => entry.name).filter(name => name.includes('/dictationHealthStore.svelte.ts')).pop();
  (await import(url)).dictationHealth.failure = { kind: 'auth-401', provider: id, message: '' };
}, provider);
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
    await expect(speechStep(page)).toContainText('Online. Your voice goes to OpenAI, to compare with this computer.');
    await expect(speechStep(page)).not.toContainText('stays');
    await expect(cleanupStep(page)).toContainText('The text goes to Groq.');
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
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: ['openai/gpt-transcribe'], cleanup_default_model: 'groq/qwen/qwen3.8-27b', advanced_model_ui: true });
    const state = await fakeKeys(page, ['groq', 'openai', 'google']);
    await openModels(page);
    const compare = page.getByRole('switch', { name: 'Compare two speech models', exact: true });
    await expect(compare).not.toBeChecked();
    const first = held(page);
    state.saving = { wait: first.wait, fail: true };
    await compare.click();
    const gemini = page.locator('[data-setting-target="api-key-google"]');
    await gemini.locator('.hit').click();
    await gemini.getByRole('button', { name: 'Use as a backup', exact: true }).click();
    first.release();
    await expect.poll(async () => { const all = await session.invoke('get_all_settings'); return [all.dual_transcription_enabled, all.transcription_fallback_models.length]; }).toEqual([true, 2]);
    await expect(compare).toBeChecked();
    // On its own, a failed save puts the switch back.
    state.failSaves = true;
    await compare.click();
    await expect(notice(page)).toContainText('Could not save this choice');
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
    // These are the models of Balanced, with other backups.
    await expect.poll(saved).toEqual({ mode: 'balanced', ...chosen });
    await expect(fastest).toBeChecked();
    await expect(speechStep(page)).toContainText('Your voice goes to Groq or OpenAI.');
    await expect(cleanupStep(page)).toContainText('The text goes to Groq or Gemini.');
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
    await undoButton(page).click();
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

test('Undo only takes back the last change', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => { const all = await session.invoke('get_all_settings'); return [all.transcription_default_model, all.transcription_fallback_models]; };
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq', 'openai', 'google'], { downloaded: ['parakeet-v3', 'qwen2.5-1.5b-instruct'] });
    await openModels(page);
    await page.getByRole('button', { name: 'Use OpenAI', exact: true }).click();
    await expect(undoButton(page)).toBeVisible();
    const groq = page.locator('[data-setting-target="api-key-groq"]');
    await groq.locator('.hit').click();
    await groq.getByRole('button', { name: 'Stop using as backup', exact: true }).click();
    await expect(notice(page)).toContainText('Groq is no longer a backup.');
    await expect.poll(saved).toEqual(['openai/gpt-transcribe', []]);
    await undoButton(page).click();
    await expect.poll(saved).toEqual(['openai/gpt-transcribe', ['groq/whisper-large-v3-turbo']]);
    // A switch is its own way back, and an older Undo would throw that change away.
    await groq.getByRole('button', { name: 'Stop using as backup', exact: true }).click();
    await expect(undoButton(page)).toBeVisible();
    await page.getByRole('switch', { name: 'Keep working offline', exact: true }).click();
    await expect(undoButton(page)).toHaveCount(0);
  } finally { await restore(page, session, before); }
});

test('Undo goes away when the models were changed from outside', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq', 'openai', 'google']);
    await openModels(page);
    await page.locator('[data-setting-target="api-key-openai"]').getByRole('button', { name: 'Use OpenAI', exact: true }).click();
    const undo = undoButton(page);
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

/** Where everything that stays on the page sits, so a test can tell whether any of it moved. */
const positions = page => page.locator('.models-body').evaluate(body => {
  const spots = {};
  const note = (key, el, edges) => { const box = el.getBoundingClientRect(); spots[key] = edges.map(edge => Math.round(box[edge])).join(' '); };
  for (const el of body.querySelectorAll('h3, h4, [role="radio"], [role="switch"], .tile-btn-primary, [data-setting-target]:not(.actions)')) {
    note(`${el.getAttribute('data-setting-target') ?? el.getAttribute('aria-label')?.split('.')[0] ?? el.textContent.trim()}`, el, ['left', 'top', 'right', 'bottom']);
  }
  // Links at the right edge grow to the left when a count in them changes.
  for (const el of body.querySelectorAll('.actions')) note(`links under ${el.closest('section').ariaLabel}`, el, ['top', 'right', 'bottom']);
  return spots;
});

test('trying every speed moves nothing on the page', async ({ page, session }, testInfo) => {
  const before = await session.invoke('get_all_settings');
  try {
    // Quality compares two services, so it is the one that changes the most.
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: ['openai/gpt-transcribe'], cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_fallback_models: ['openai/gpt-6-luna'], advanced_model_ui: true });
    await fakeKeys(page, ['groq', 'openai', 'google'], { downloaded: ['parakeet-v3'] });
    await openModels(page);
    const levels = page.getByRole('radiogroup', { name: 'Speed or quality' });
    await expect(levels.getByRole('radio')).toHaveText(['Fastest', 'Balanced', 'Quality', 'Custom']);
    await levels.scrollIntoViewIfNeeded();
    // More options was left open, and it finishes opening just after the page appears.
    await page.locator('.disclosure-body').evaluate(el => Promise.all(el.getAnimations().map(animation => animation.finished)));
    const start = await positions(page);
    expect(Object.keys(start).length).toBeGreaterThan(20);
    for (const name of ['Balanced', 'Quality', 'Custom', 'Fastest', 'Quality', 'Balanced', 'Custom', 'Balanced', 'Fastest']) {
      await levels.getByRole('radio', { name, exact: true }).click();
      await expect(levels.getByRole('radio', { name, exact: true })).toBeChecked();
      for (let look = 0; look < 6; look++) {
        expect(await positions(page), `${name}, look ${look}`).toEqual(start);
        await page.waitForTimeout(60);
      }
    }
    await page.screenshot({ path: testInfo.outputPath('models-speeds.png') });
  } finally { await restore(page, session, before); }
});

for (const [start, cleanup] of [['Custom', 'openai/gpt-6.1-terra'], ['Balanced', 'openai/gpt-6-luna']]) {
  test(`going back to ${start} brings back the models it had`, async ({ page, session }) => {
    const before = await session.invoke('get_all_settings');
    // Both sets mix two services, which no speed of one service would give back.
    const chosen = { transcription_default_model: 'groq/whisper-large-v3', transcription_fallback_models: ['openai/gpt-transcribe'], cleanup_default_model: cleanup, cleanup_fallback_models: ['groq/qwen/qwen3.8-27b'] };
    const saved = async () => { const all = await session.invoke('get_all_settings'); return Object.fromEntries(Object.keys(chosen).map(key => [key, all[key]])); };
    try {
      await setup(session, chosen);
      await fakeKeys(page, ['groq', 'openai']);
      await openModels(page);
      const levels = page.getByRole('radiogroup', { name: 'Speed or quality' });
      const back = levels.getByRole('radio', { name: start, exact: true });
      await expect(back).toBeChecked();
      for (const name of ['Fastest', 'Quality']) {
        await levels.getByRole('radio', { name, exact: true }).click();
        await expect.poll(saved).not.toEqual(chosen);
      }
      await back.click();
      await expect.poll(saved).toEqual(chosen);
      await expect(back).toBeChecked();
    } finally { await restore(page, session, before); }
  });
}

test('backups can be put in order and removed with the keyboard', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => (await session.invoke('get_all_settings')).transcription_fallback_models;
  try {
    const [openai, gemini, local] = ['openai/gpt-transcribe', 'google/gemini-3.5-flash', 'local/parakeet-v3'];
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: [openai, gemini, local], cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq', 'openai'], { downloaded: ['parakeet-v3'] });
    await openModels(page);
    const opener = speechStep(page).getByRole('button', { name: 'Speech: 3 backups, 1 not ready', exact: true });
    await opener.focus();
    await page.keyboard.press('Enter');
    const dialog = page.getByRole('dialog', { name: 'Backups for speech' });
    const rows = dialog.getByRole('list', { name: 'Backups, in order' }).getByRole('listitem');
    await expect(rows).toHaveText([/^\s*OpenAI/, /^\s*Gemini.*Not connected/, /^\s*This computer/]);
    // One name for this device everywhere, for people who hear the page too.
    await expect(dialog.getByRole('button', { name: 'Remove Parakeet V3 from the backups', exact: true })).toBeVisible();
    await dialog.getByRole('button', { name: /^Move OpenAI.* later$/ }).focus();
    await page.keyboard.press('Enter');
    await expect.poll(saved).toEqual([gemini, openai, local]);
    // The keyboard stays on the row it moved, so pressing it again moves it on.
    await expect(rows.nth(1).getByRole('button', { name: /^Move OpenAI.* later$/ })).toBeFocused();
    await page.keyboard.press('Enter');
    await expect.poll(saved).toEqual([gemini, local, openai]);
    await expect(rows.nth(2).getByRole('button', { name: /^Move OpenAI.* earlier$/ })).toBeFocused();
    // Its own height, which the small zoom while it opens does not change.
    const height = () => dialog.evaluate(el => el.offsetHeight);
    const full = await height();
    await dialog.getByRole('button', { name: /^Remove gemini-3.5-flash / }).focus();
    await page.keyboard.press('Enter');
    await expect.poll(saved).toEqual([local, openai]);
    await expect(rows).toHaveCount(2);
    await expect(dialog.getByRole('list', { name: 'Backups, in order' })).toBeFocused();
    expect(await height()).toBe(full);
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await expect(speechStep(page).getByRole('button', { name: 'Speech: 2 backups', exact: true })).toBeFocused();
  } finally { await restore(page, session, before); }
});

test('with nothing set up, the page asks where dictation should run', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: null, cleanup_default_model: null });
    await fakeKeys(page, [], { downloaded: [] });
    await openModels(page);
    await expect(page.getByTestId('dictation-status')).toContainText('Dictation is not set up yet');
    await expect(page.getByTestId('dictation-status')).not.toContainText('Groq');
    for (const step of [speechStep(page), cleanupStep(page)]) await expect(step).toContainText('Not set up');
    await expect(page.locator('.models-body')).not.toContainText('In use');
    // There is no model to pick yet, so the button takes the keyboard to the choices instead of an empty picker.
    for (const step of [speechStep(page), cleanupStep(page)]) {
      await step.locator('.tile-btn-primary').focus();
      await page.keyboard.press('Enter');
      await expect(page.locator('.models-body .hit').first()).toBeFocused();
      await expect(page.locator('.picker-card')).toHaveCount(0);
    }
  } finally { await restore(page, session, before); }
});

test('opening the page never shows a problem that is not there, and nothing on it slides into place', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq']);
    // Looks at the page on every frame from the first one on. Before the saved settings arrive it is still invisible.
    await page.addInitScript(() => {
      const seen = window.__opening = { problems: [], heights: [] };
      const look = () => {
        const body = document.querySelector('.models-body');
        if (body) for (const problem of body.querySelectorAll('.problem .title')) seen.problems.push(problem.textContent);
        if (body && Number(getComputedStyle(body).opacity) > 0) seen.heights.push(body.offsetHeight);
        requestAnimationFrame(look);
      };
      requestAnimationFrame(look);
    });
    await openModels(page);
    await expect.poll(() => page.locator('.models-body').evaluate(el => getComputedStyle(el).opacity)).toBe('1');
    await page.waitForTimeout(300);
    const seen = await page.evaluate(() => window.__opening);
    expect(seen.problems).toEqual([]);
    expect(seen.heights.length).toBeGreaterThan(5);
    expect([...new Set(seen.heights)]).toHaveLength(1);
  } finally { await restore(page, session, before); }
});

test('cleanup can be turned off and on again from its own step', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => (await session.invoke('get_all_settings')).cleanup_enabled;
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq']);
    await openModels(page);
    await cleanupStep(page).getByRole('button', { name: 'Turn off cleanup', exact: true }).focus();
    await page.keyboard.press('Enter');
    await expect.poll(saved).toBe(false);
    await expect(cleanupStep(page)).toContainText('Your words are typed as you said them.');
    // The keyboard is on the way back, and so is Undo.
    await expect(cleanupStep(page).getByRole('button', { name: 'Turn on cleanup', exact: true })).toBeFocused();
    await undoButton(page).click();
    await expect.poll(saved).toBe(true);
    await cleanupStep(page).getByRole('button', { name: 'Turn off cleanup', exact: true }).click();
    await expect.poll(saved).toBe(false);
    await cleanupStep(page).getByRole('button', { name: 'Turn on cleanup', exact: true }).click();
    await expect.poll(saved).toBe(true);
    await expect(cleanupStep(page)).toContainText('The text goes to Groq.');
  } finally { await restore(page, session, before); }
});

test('cleanup that Style leaves out is not shown as sending text', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'openai/gpt-6-luna' });
    await fakeKeys(page, ['groq', 'openai']);
    // A context that has its own cleanup would still use the model.
    await page.route('**/__verenu_dev/invoke', async route => {
      const { command, args } = route.request().postDataJSON();
      const reply = body => route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(body) });
      if (command === 'get_setting' && args.key === 'cleanup_intensity') return reply('none');
      if (command === 'get_setting' && args.key === 'app_mappings') return reply([]);
      if (command === 'get_contexts') { const response = await route.fetch(); return route.fulfill({ response, json: (await response.json()).map(context => ({ ...context, cleanup_intensity: null })) }); }
      return route.fallback();
    });
    await openModels(page);
    await expect(cleanupStep(page)).toContainText('Not used now. Cleanup is off in Style, so no text is sent.');
    await expect(cleanupStep(page)).not.toContainText('The text goes to');
    await expect(page.locator('[data-setting-target="api-key-openai"]')).not.toContainText('Does cleanup');
    // Another model changes nothing until Style asks for cleanup, so the message does not say that it is used now.
    await cleanupStep(page).getByRole('button', { name: /^Change the cleanup model/ }).click();
    await page.locator('.picker-card .row-main', { hasText: 'Qwen3.8 27B' }).first().click();
    await expect(notice(page)).toContainText('Cleanup is set to Qwen3.8 27B, but it is off in Style, so nothing changes yet.');
    await undoButton(page).click();
    await expect(cleanupStep(page)).toContainText('OpenAI');
    await cleanupStep(page).getByRole('button', { name: 'Open Style', exact: true }).click();
    await expect(page.getByRole('heading', { name: 'Style', exact: true })).toBeVisible();
    // Comparing two speech models needs cleanup to make one text of them, so that is said.
    await page.locator('[data-debug-id="settings.models"]').click();
    await page.getByRole('radio', { name: 'Quality', exact: true }).click();
    await expect(notice(page)).toContainText('Cleanup is off in Style, but merging what two models heard needs it, so the text goes to OpenAI.');
    await expect(cleanupStep(page)).toContainText('The text goes to OpenAI to be merged.');
    await page.getByRole('radio', { name: 'Fastest', exact: true }).click();
    await expect(cleanupStep(page)).toContainText('Not used now.');
  } finally { await restore(page, session, before); }
});

test('a service that is only connected does not join when the speed changes', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq', 'openai', 'google']);
    await openModels(page);
    const levels = page.getByRole('radiogroup', { name: 'Speed or quality' });
    await expect(levels.getByRole('radio', { name: 'Fastest', exact: true })).toBeChecked();
    for (const [name, backups] of [['Balanced', []], ['Quality', ['groq/whisper-large-v3-turbo']]]) {
      await levels.getByRole('radio', { name, exact: true }).click();
      await expect(levels.getByRole('radio', { name, exact: true })).toBeChecked();
      await expect.poll(async () => { const all = await session.invoke('get_all_settings'); return [all.transcription_default_model, all.transcription_fallback_models, all.cleanup_fallback_models]; })
        .toEqual(['groq/whisper-large-v3', backups, []]);
    }
    await expect(speechStep(page)).toContainText('Your voice goes to Groq.');
  } finally { await restore(page, session, before); }
});

test('switching away from this computer says that the voice goes online', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'local/parakeet-v3', cleanup_enabled: false });
    await fakeKeys(page, ['groq', 'openai'], { downloaded: ['parakeet-v3'] });
    await openModels(page);
    await expect(speechStep(page)).toContainText('Your voice stays here.');
    await page.getByRole('button', { name: 'Use OpenAI', exact: true }).click();
    // Groq is connected too, but nobody chose it.
    await expect(notice(page)).toContainText('Switched to OpenAI. Your voice now goes online.');
    await expect(notice(page)).not.toContainText('Groq');
    await expect.poll(async () => (await session.invoke('get_all_settings')).transcription_fallback_models).toEqual(['local/parakeet-v3']);
    await undoButton(page).click();
    await expect(speechStep(page)).toContainText('Your voice stays here.');
  } finally { await restore(page, session, before); }
});

test('changing a model by hand says that the fastest service is no longer picked', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const mode = async () => (await session.invoke('get_all_settings')).model_selection_mode;
  try {
    await setup(session, {
      transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: ['openai/gpt-transcribe'], model_selection_mode: 'fastest',
      cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_fallback_models: ['openai/gpt-6-luna'],
    });
    await fakeKeys(page, ['groq', 'openai']);
    await openModels(page);
    await expect(speechStep(page)).toContainText('Whichever is fastest');
    await speechStep(page).getByRole('button', { name: /^Change the speech model/ }).click();
    await page.locator('.picker-card .model-row', { hasText: 'Whisper Large v3' }).last().locator('.row-main').click();
    await expect.poll(mode).toBe('manual');
    await expect(notice(page)).toContainText('Speech now uses Whisper Large v3 from Groq. OpenAI is now a backup. Verenu no longer picks the fastest service.');
    await undoButton(page).click();
    await expect.poll(mode).toBe('fastest');
    await expect(speechStep(page)).toContainText('Whichever is fastest');
  } finally { await restore(page, session, before); }
});

test('a service that turned its key down is named, and so is the one that fills in', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: ['openai/gpt-transcribe'], cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq', 'openai']);
    await openModels(page);
    await rejectKey(page, 'groq');
    await expect(speechStep(page)).toContainText('key not accepted');
    await expect(cleanupStep(page)).toContainText('key not accepted');
    await expect(page.locator('[data-setting-target="api-key-groq"]')).toContainText('Key not accepted');
    await expect(page.locator('[data-setting-target="api-key-openai"]')).toContainText('Does speech for now');
    // The box, both steps and the list tell the same story.
    await expect(speechStep(page)).toContainText('Online. Groq does not accept your key, so OpenAI does it for now.');
    await expect(cleanupStep(page)).toContainText('Groq does not accept your key, so your words are typed as you said them.');
    const box = page.locator('.models-body .problem');
    await expect(box).toContainText('For now, OpenAI does it instead, without cleanup.');
    await expect(box).not.toHaveClass(/blocked/);
    // The key can be typed in the box or in the list, one of them at a time.
    await box.getByRole('button', { name: 'Replace the key', exact: true }).click();
    const groq = page.locator('[data-setting-target="api-key-groq"]');
    await groq.locator('.hit').click();
    await expect(box.getByRole('textbox')).toBeVisible();
    await groq.getByRole('button', { name: 'Replace Groq key', exact: true }).click();
    await expect(groq.getByRole('textbox')).toBeFocused();
    await expect(box.getByRole('textbox')).toHaveCount(0);
    await box.getByRole('button', { name: 'Replace the key', exact: true }).click();
    await expect(box.getByRole('textbox')).toBeFocused();
    await expect(groq.getByRole('textbox')).toHaveCount(0);
    await box.getByRole('button', { name: 'Cancel', exact: true }).click();
    // Pressing the way out shows where it leads.
    await page.getByRole('button', { name: 'Use something else', exact: true }).click();
    await expect(page.locator('.services')).toHaveClass(/settings-search-hit/);
    await expect(page.locator('.services .hit').first()).toBeFocused();
    await expect(page.locator('.services')).not.toHaveClass(/settings-search-hit/);
  } finally { await restore(page, session, before); }
});

test('the first download keeps the page still, and giving it up asks again', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: null, cleanup_default_model: null });
    const state = await fakeKeys(page, [], { downloaded: [] });
    const hold = held(page);
    state.downloading = hold.wait;
    await openModels(page);
    const status = page.getByTestId('dictation-status');
    // Measured inside the page, because it may scroll to a button that is pressed.
    const top = () => page.locator('.services').evaluate(el => Math.round(el.getBoundingClientRect().top - el.closest('.models-body').getBoundingClientRect().top));
    // With nothing to pick from, the step leads to the choices.
    await speechStep(page).getByRole('button', { name: /^Choose what does speech/ }).click();
    const local = page.locator('[data-setting-target="model-presets"]');
    await expect(local.locator('.hit')).toBeFocused();
    const start = await top();
    await local.locator('.hit').click();
    await local.getByRole('button', { name: /^Download and use/ }).first().click();
    await expect(status).toContainText('Its model is downloading to this computer.');
    await expect(status).not.toContainText('Groq');
    await expect(speechStep(page)).toContainText('Downloading');
    await expect(local).toContainText('Downloading');
    expect(await top()).toBe(start);
    await local.getByRole('button', { name: 'Cancel download', exact: true }).click();
    await expect(status).toContainText('Choose where it runs below');
    expect(await top()).toBe(start);
  } finally { await restore(page, session, before); }
});

test('taking out the last backup leaves the keyboard on the page', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: ['openai/gpt-transcribe'], cleanup_default_model: 'groq/qwen/qwen3.8-27b', advanced_model_ui: true });
    await fakeKeys(page, ['groq', 'openai']);
    await openModels(page);
    const compare = page.getByRole('switch', { name: 'Compare two speech models', exact: true });
    await expect(compare).toBeEnabled();
    await speechStep(page).getByRole('button', { name: 'Speech: 1 backup', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Backups for speech' });
    await dialog.getByRole('button', { name: /^Remove / }).focus();
    await page.keyboard.press('Enter');
    await expect(dialog).toContainText('No backups. If Groq does not answer, dictation stops.');
    await page.keyboard.press('Escape');
    await expect(speechStep(page).getByRole('button', { name: 'Add a backup for speech', exact: true })).toBeFocused();
    // One model has nothing to compare with.
    await expect(compare).toBeDisabled();
  } finally { await restore(page, session, before); }
});

test('trying a service makes the old one its backup, and going back brings back exactly what was there', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => { const all = await session.invoke('get_all_settings'); return [all.transcription_default_model, all.transcription_fallback_models, all.cleanup_default_model, all.cleanup_fallback_models]; };
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq', 'openai', 'google']);
    await openModels(page);
    await page.getByRole('button', { name: 'Use OpenAI', exact: true }).click();
    await expect(notice(page)).toContainText('Switched to OpenAI. Groq is now a backup.');
    await expect.poll(saved).toEqual(['openai/gpt-transcribe', ['groq/whisper-large-v3-turbo'], 'openai/gpt-6-luna', ['groq/qwen/qwen3.8-27b']]);
    const groq = page.locator('[data-setting-target="api-key-groq"]');
    await groq.locator('.hit').click();
    await groq.getByRole('button', { name: 'Use Groq', exact: true }).click();
    await expect(notice(page)).toContainText('Back to Groq, with everything as it was.');
    await expect.poll(saved).toEqual(['groq/whisper-large-v3-turbo', [], 'groq/qwen/qwen3.8-27b', []]);
    await expect(page.getByRole('radio', { name: 'Fastest', exact: true })).toBeChecked();
    // Something else was changed in between, so that choice stays and only the service changes.
    await page.getByRole('button', { name: 'Use OpenAI', exact: true }).click();
    await expect.poll(async () => (await saved())[0]).toBe('openai/gpt-transcribe');
    await cleanupStep(page).getByRole('button', { name: 'Turn off cleanup', exact: true }).click();
    await page.getByRole('button', { name: 'Use Groq', exact: true }).click();
    await expect(notice(page)).toContainText('Switched to Groq.');
    await expect.poll(async () => (await saved()).slice(0, 2)).toEqual(['groq/whisper-large-v3-turbo', ['openai/gpt-transcribe']]);
    await expect(cleanupStep(page)).toContainText('Off');
  } finally { await restore(page, session, before); }
});

test('connecting the first service never looks like a problem', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: null, cleanup_default_model: null });
    await fakeKeys(page, [], { downloaded: [] });
    await openModels(page);
    await page.evaluate(() => {
      const seen = window.__seen = new Set();
      const look = () => {
        for (const el of document.querySelectorAll('.models-body .problem .title, .models-body .ui-badge, .models-body .out')) seen.add(el.textContent.trim());
        requestAnimationFrame(look);
      };
      look();
    });
    await page.getByRole('button', { name: 'Connect OpenAI', exact: true }).click();
    const row = page.locator('[data-setting-target="api-key-openai"]');
    await row.getByRole('textbox').fill('made-up-key');
    await row.getByRole('button', { name: 'Connect and use OpenAI', exact: true }).click();
    await expect(speechStep(page)).toContainText('Your voice goes to OpenAI.');
    await expect(page.locator('.models-body .problem')).toHaveCount(0);
    await page.waitForTimeout(500);
    expect(await page.evaluate(() => [...window.__seen].sort())).toEqual(['Dictation is not set up yet', 'In use']);
  } finally { await restore(page, session, before); }
});

test('files of a size can be deleted', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    const state = await fakeKeys(page, ['groq'], { downloaded: ['parakeet-v3', 'qwen2.5-1.5b-instruct'] });
    await openModels(page);
    const local = page.locator('[data-setting-target="model-presets"]');
    await local.locator('.hit').click();
    await local.getByRole('button', { name: 'Delete files', exact: true }).first().click();
    await page.getByRole('alertdialog').or(page.getByRole('dialog')).getByRole('button', { name: 'Delete files', exact: true }).click();
    await expect.poll(() => state.downloaded.size).toBe(0);
    await expect(local.getByRole('button', { name: 'Delete files', exact: true })).toHaveCount(0);
  } finally { await restore(page, session, before); }
});

test('deleting a size keeps the model that dictation uses, and says when offline stops', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'local/parakeet-v3', cleanup_default_model: 'local/qwen2.5-1.5b-instruct' });
    // Fastest and Balanced hear with the same model and tidy up with another one.
    const state = await fakeKeys(page, ['groq'], { downloaded: ['parakeet-v3', 'qwen2.5-1.5b-instruct', 'qwen2.5-3b-instruct'] });
    await openModels(page);
    const local = page.locator('[data-setting-target="model-presets"]');
    const dialog = page.getByRole('alertdialog').or(page.getByRole('dialog'));
    const remove = async (size, reason) => {
      await local.locator('.size', { hasText: size }).getByRole('button', { name: 'Delete files', exact: true }).click();
      await expect(dialog).toContainText(reason);
      await dialog.getByRole('button', { name: 'Delete files', exact: true }).click();
      await expect(dialog).toHaveCount(0);
      await expect(notice(page)).toContainText(`The ${size} files are deleted.`);
    };
    await local.locator('.hit').click();
    await remove('Balanced', 'Parakeet V3 stays, because dictation uses it.');
    await expect.poll(() => [...state.downloaded].sort()).toEqual(['parakeet-v3', 'qwen2.5-1.5b-instruct']);
    await expect(speechStep(page)).toContainText('Your voice stays here.');

    await setup(session, {
      transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: ['local/parakeet-v3'],
      cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_fallback_models: ['local/qwen2.5-1.5b-instruct'],
    });
    await openModels(page);
    await local.locator('.hit').click();
    await remove('Fastest', 'Keep working offline needs these files, so it stops.');
    await expect.poll(() => state.downloaded.size).toBe(0);
    await expect(notice(page)).toContainText('Dictation no longer works offline.');
    await expect(page.getByRole('switch', { name: 'Keep working offline', exact: true })).not.toBeChecked();
  } finally { await restore(page, session, before); }
});

test('Quality stops comparing without cleanup, and starts again with it', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => { const all = await session.invoke('get_all_settings'); return [all.transcription_default_model, all.dual_transcription_enabled, all.cleanup_enabled]; };
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b', advanced_model_ui: true });
    await fakeKeys(page, ['groq', 'openai']);
    await openModels(page);
    const [speeds, quality] = [page.getByRole('radio'), page.getByRole('radio', { name: 'Quality', exact: true })];
    const compare = page.getByRole('switch', { name: 'Compare two speech models', exact: true });
    await quality.click();
    await expect.poll(saved).toEqual(['groq/whisper-large-v3', true, true]);
    const names = await speeds.allInnerTexts();
    await cleanupStep(page).getByRole('button', { name: 'Turn off cleanup', exact: true }).click();
    // Without cleanup nothing puts the two texts together, and both would still be billed.
    await expect.poll(saved).toEqual(['groq/whisper-large-v3', false, false]);
    await expect(notice(page)).toContainText('Verenu stops comparing two speech models');
    await expect(compare).toBeDisabled();
    await expect(quality).toBeChecked();
    expect(await speeds.allInnerTexts()).toEqual(names);
    await cleanupStep(page).getByRole('button', { name: 'Turn on cleanup', exact: true }).click();
    await expect.poll(saved).toEqual(['groq/whisper-large-v3', true, true]);
    await expect(notice(page)).toContainText('Verenu compares two speech models again.');
    await expect(quality).toBeChecked();
  } finally { await restore(page, session, before); }
});

test('cleanup that is off follows the service, so turning it on sends no text elsewhere', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_enabled: false });
    await fakeKeys(page, ['groq', 'openai']);
    await openModels(page);
    await page.getByRole('button', { name: 'Use OpenAI', exact: true }).click();
    await expect(notice(page)).toContainText('Switched to OpenAI.');
    expect((await session.invoke('get_all_settings')).cleanup_enabled).toBe(false);
    await cleanupStep(page).getByRole('button', { name: 'Turn on cleanup', exact: true }).click();
    await expect(notice(page)).toContainText('Cleanup is on. The text goes to OpenAI, or to a backup if that fails.');
    await expect(cleanupStep(page)).toContainText('The text goes to OpenAI, or to a backup if that fails.');
  } finally { await restore(page, session, before); }
});

test('removing the key of a service that fills in warns about it', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: ['openai/gpt-transcribe'], cleanup_enabled: false, cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    // Groq is chosen and has no key, so OpenAI does the work.
    await fakeKeys(page, ['openai']);
    await openModels(page);
    const openai = page.locator('[data-setting-target="api-key-openai"]');
    await expect(openai).toContainText('In use for now');
    await openai.locator('.hit').click();
    await openai.getByRole('button', { name: 'Remove OpenAI', exact: true }).click();
    await expect(page.getByRole('dialog')).toContainText('Dictation uses OpenAI now, so it stops working until');
  } finally { await restore(page, session, before); }
});

test('a download that something else was chosen over goes on, and is not used by itself', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => (await session.invoke('get_all_settings')).transcription_default_model;
  const files = ['parakeet-v3', 'qwen2.5-1.5b-instruct'];
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    const state = await fakeKeys(page, ['groq', 'openai'], { downloaded: [] });
    const download = held(page);
    state.downloading = download.wait;
    await openModels(page);
    const local = page.locator('[data-setting-target="model-presets"]');
    await local.locator('.hit').click();
    await local.getByRole('button', { name: 'Download and use Fastest', exact: true }).click();
    await page.getByRole('button', { name: 'Use OpenAI', exact: true }).click();
    await expect(notice(page)).toContainText('The download goes on, to use later.');
    // Opened again while the files are still on their way.
    await openModels(page);
    await expect(local).toContainText('Downloading');
    await local.locator('.hit').click();
    await expect(local).toContainText('Downloading, to use later.');
    await expect(local.getByRole('button', { name: 'Cancel download', exact: true })).toBeVisible();
    download.release();
    await expect.poll(() => [...state.downloaded].sort()).toEqual(files);
    await openModels(page);
    expect(await saved()).toBe('openai/gpt-transcribe');
    await local.getByRole('button', { name: 'Use This computer', exact: true }).click();
    await expect.poll(saved).toBe('local/parakeet-v3');
    await expect(notice(page)).toContainText('Dictation now runs on this computer.');
  } finally { await restore(page, session, before); }
});

test('a backup can be used, and a missing one can be downloaded where it is listed', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => { const all = await session.invoke('get_all_settings'); return [all.transcription_default_model, all.transcription_fallback_models]; };
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: ['openai/gpt-transcribe', 'local/parakeet-v3'], cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    const state = await fakeKeys(page, ['groq', 'openai'], { downloaded: [] });
    await openModels(page);
    await speechStep(page).getByRole('button', { name: 'Speech: 2 backups, 1 not ready', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Backups for speech' });
    await dialog.getByRole('button', { name: /^Download / }).click();
    await expect.poll(() => [...state.downloaded]).toEqual(['parakeet-v3']);
    await expect(dialog.getByRole('button', { name: /^Download / })).toHaveCount(0);
    await dialog.getByRole('button', { name: 'Done', exact: true }).click();
    await expect(speechStep(page).getByRole('button', { name: 'Speech: 2 backups', exact: true })).toBeVisible();
    const openai = page.locator('[data-setting-target="api-key-openai"]');
    await expect(openai).toContainText('Backup');
    await openai.getByRole('button', { name: 'Use OpenAI', exact: true }).click();
    await expect.poll(saved).toEqual(['openai/gpt-transcribe', ['groq/whisper-large-v3-turbo', 'local/parakeet-v3']]);
  } finally { await restore(page, session, before); }
});

test('while the fastest service is picked, the others are not called backups', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: ['openai/gpt-transcribe'], cleanup_default_model: 'groq/qwen/qwen3.8-27b', model_selection_mode: 'fastest' });
    await fakeKeys(page, ['groq', 'openai']);
    await openModels(page);
    await speechStep(page).getByRole('button', { name: /^Speech: other services/ }).click();
    await expect(page.getByRole('dialog', { name: 'Other services for speech' })).toContainText('Groq or one of these goes first, whichever is fastest.');
  } finally { await restore(page, session, before); }
});

test('picking the fastest service and comparing two do not both stay on', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, {
      transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: ['openai/gpt-transcribe'], dual_transcription_enabled: true,
      cleanup_default_model: 'groq/qwen/qwen3.8-27b', advanced_model_ui: true,
    });
    await fakeKeys(page, ['groq', 'openai']);
    await openModels(page);
    const [fastest, compare] = ['Pick the fastest service', 'Compare two speech models'].map(name => page.getByRole('switch', { name, exact: true }));
    await expect(compare).toBeChecked();
    await fastest.click();
    await expect(compare).not.toBeChecked();
    await expect(notice(page)).toContainText('no longer compares two speech models');
    await compare.click();
    await expect(fastest).not.toBeChecked();
    await expect(notice(page)).toContainText('It no longer picks the fastest service.');
  } finally { await restore(page, session, before); }
});

test('the keyboard stays where a button was that goes away', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq', 'openai']);
    await openModels(page);
    await speechStep(page).getByRole('button', { name: 'Add a backup for speech', exact: true }).focus();
    await page.keyboard.press('Enter');
    await page.locator('.picker-card .row-main', { hasText: 'GPT Transcribe' }).first().focus();
    await page.keyboard.press('Enter');
    await expect(speechStep(page).getByRole('button', { name: 'Speech: 1 backup', exact: true })).toBeFocused();
    await page.getByRole('button', { name: /^Show \d more$/ }).focus();
    await page.keyboard.press('Enter');
    await expect(page.locator('[data-setting-target="api-key-assemblyai"] .hit')).toBeFocused();
  } finally { await restore(page, session, before); }
});

test('a key that was turned down is still marked after switching away, until it is replaced', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq', 'openai']);
    await openModels(page);
    await rejectKey(page, 'groq');
    await page.getByRole('button', { name: 'Use OpenAI', exact: true }).click();
    // It would be no use as a backup.
    await expect(speechStep(page).getByRole('button', { name: 'Add a backup for speech', exact: true })).toBeVisible();
    await expect(page.locator('.models-body .problem')).toHaveCount(0);
    const groq = page.locator('[data-setting-target="api-key-groq"]');
    await expect(groq).toContainText('Key not accepted');
    await expect(groq.getByRole('button', { name: 'Use Groq', exact: true })).toHaveCount(0);
    await groq.getByRole('button', { name: 'Replace key Groq', exact: true }).click();
    await groq.getByRole('textbox', { name: /Groq/ }).fill('made-up');
    await page.keyboard.press('Enter');
    await expect(groq).not.toContainText('Key not accepted');
    await expect(groq.getByRole('button', { name: 'Use Groq', exact: true })).toBeVisible();
  } finally { await restore(page, session, before); }
});

test('going to this computer and back brings back the speed and the backups', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => { const all = await session.invoke('get_all_settings'); return [all.transcription_default_model, all.transcription_fallback_models, all.cleanup_default_model, all.cleanup_fallback_models]; };
  try {
    await setup(session, {
      transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: ['openai/gpt-transcribe'],
      cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_fallback_models: ['openai/gpt-6-luna'],
    });
    await fakeKeys(page, ['groq', 'openai'], { downloaded: ['parakeet-v3', 'qwen2.5-1.5b-instruct'] });
    await openModels(page);
    await expect(page.getByRole('radio', { name: 'Fastest', exact: true })).toBeChecked();
    await page.getByRole('button', { name: 'Use This computer', exact: true }).click();
    await expect(notice(page)).toContainText('Your online backups are off, so nothing goes online.');
    await expect(speechStep(page)).toContainText('Your voice stays here.');
    await expect.poll(async () => (await saved())[0]).toBe('local/parakeet-v3');
    await page.getByRole('button', { name: 'Use Groq', exact: true }).click();
    await expect.poll(async () => { const [speech, backups, cleanup, tidy] = await saved(); return [speech, backups[0], cleanup, tidy[0]]; })
      .toEqual(['groq/whisper-large-v3-turbo', 'openai/gpt-transcribe', 'groq/qwen/qwen3.8-27b', 'openai/gpt-6-luna']);
    await expect(page.getByRole('radio', { name: 'Fastest', exact: true })).toBeChecked();
  } finally { await restore(page, session, before); }
});

test('an exact model that is not here is downloaded, and used when it is', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => { const all = await session.invoke('get_all_settings'); return [all.transcription_default_model, all.cleanup_default_model, all.cleanup_enabled]; };
  try {
    await setup(session, { transcription_default_model: null, cleanup_default_model: null });
    const state = await fakeKeys(page, [], { downloaded: [] });
    const download = held(page);
    state.downloading = download.wait;
    await openModels(page);
    const local = page.locator('[data-setting-target="model-presets"]');
    await local.locator('.hit').click();
    await local.getByRole('button', { name: 'Pick the exact speech model', exact: true }).click();
    await page.locator('.picker-card .row-main', { hasText: 'Parakeet V3' }).first().click();
    await expect(page.locator('.picker-card')).toHaveCount(0);
    await expect(notice(page)).toContainText('Parakeet V3 is downloading. Speech uses it as soon as it is here.');
    await expect(speechStep(page)).toContainText('Downloading');
    download.release();
    await expect(notice(page)).toContainText('Speech now uses Parakeet V3 on this computer. Cleanup is off until you choose something for it.');
    // Nobody chose the cleanup service that is built in, so nothing complains about its key.
    await expect(cleanupStep(page)).toContainText('Nothing is set up for it');
    await expect(page.locator('.models-body .problem')).toHaveCount(0);
    await expect.poll(async () => (await saved())[2]).toBe(false);
    await cleanupStep(page).getByRole('button', { name: /^Choose what does cleanup/ }).click();
    await page.locator('.picker-card .row-main', { hasText: 'Qwen 2.5 1.5B' }).first().click();
    await expect(notice(page)).toContainText('Cleanup is on and uses Qwen 2.5 1.5B Instruct on this computer.');
    await expect.poll(saved).toEqual(['local/parakeet-v3', 'local/qwen2.5-1.5b-instruct', true]);
  } finally { await restore(page, session, before); }
});

test('a service that does one step can take both', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => { const all = await session.invoke('get_all_settings'); return [all.transcription_default_model, all.cleanup_default_model]; };
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'openai/gpt-6-luna' });
    await fakeKeys(page, ['groq', 'openai']);
    await openModels(page);
    const groq = page.locator('[data-setting-target="api-key-groq"]');
    await expect(groq).toContainText('Does speech');
    await groq.locator('.hit').click();
    await groq.getByRole('button', { name: 'Use Groq for both', exact: true }).click();
    await expect(notice(page)).toContainText('Groq now does both steps. OpenAI is now a backup.');
    await expect.poll(saved).toEqual(['groq/whisper-large-v3-turbo', 'groq/qwen/qwen3.8-27b']);
  } finally { await restore(page, session, before); }
});

test('General says that nothing is set up, and leads to the choices', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: null, cleanup_default_model: null });
    await fakeKeys(page, [], { downloaded: [] });
    await page.reload();
    await page.locator('[data-debug-id="nav.settings"]').click();
    await page.locator('[data-debug-id="settings.general"]').click();
    const box = page.locator('.problem');
    await expect(box).toContainText('Dictation is not set up yet');
    await expect(box).not.toContainText('Groq');
    await box.getByRole('button', { name: 'Set it up', exact: true }).click();
    await expect(page.locator('.models-body')).toBeVisible();
    await expect(speechStep(page)).toContainText('Not set up');
  } finally { await restore(page, session, before); }
});

test('a double-click counts once, also when another button comes under the pointer', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const cleanupOn = async () => (await session.invoke('get_all_settings')).cleanup_enabled;
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    const state = await fakeKeys(page, ['groq', 'openai'], { downloaded: [] });
    state.downloading = held(page).wait;
    await openModels(page);
    const local = page.locator('[data-setting-target="model-presets"]');
    await cleanupStep(page).getByRole('button', { name: 'Turn off cleanup', exact: true }).dblclick();
    await expect(cleanupStep(page).getByRole('button', { name: 'Turn on cleanup', exact: true })).toBeVisible();
    await expect.poll(cleanupOn).toBe(false);
    await local.getByRole('button', { name: 'Set up This computer', exact: true }).dblclick();
    await local.getByRole('button', { name: /^Download and use/ }).first().dblclick();
    await expect(local.getByRole('button', { name: 'Cancel download', exact: true })).toBeVisible();
    await expect(local).toContainText('Downloading. You can leave this page.');
  } finally { await restore(page, session, before); }
});

test('turning offline off and on again brings back what was there', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  const saved = async () => { const all = await session.invoke('get_all_settings'); return [all.transcription_fallback_models, all.cleanup_fallback_models, all.model_selection_mode]; };
  try {
    await setup(session, {
      transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: ['local/parakeet-v3', 'openai/gpt-transcribe'],
      cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_fallback_models: ['openai/gpt-6-luna'], model_selection_mode: 'fastest',
    });
    const state = await fakeKeys(page, ['groq', 'openai'], { downloaded: ['parakeet-v3'] });
    await openModels(page);
    const offline = page.getByRole('switch', { name: 'Keep working offline', exact: true });
    await expect(offline).toBeChecked();
    await offline.click();
    // An automatic order has nothing to do with this computer.
    await expect.poll(saved).toEqual([['openai/gpt-transcribe'], ['openai/gpt-6-luna'], 'fastest']);
    const row = page.locator('[data-setting-target="models-offline"]');
    await expect(row).toContainText('This computer does speech when there is no internet, without cleanup.');
    await expect(row).not.toContainText('download');
    await offline.click();
    await expect.poll(saved).toEqual([['local/parakeet-v3', 'openai/gpt-transcribe'], ['openai/gpt-6-luna'], 'fastest']);
    expect([...state.downloaded]).toEqual(['parakeet-v3']);
  } finally { await restore(page, session, before); }
});

test('a first service that only does cleanup does not put another one in charge of speech', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: null, cleanup_default_model: null, custom_providers: [{ ...provider, supports_transcription: false, transcription_models: [] }] });
    await fakeKeys(page, [], { downloaded: [] });
    await openModels(page);
    await expect(speechStep(page)).toContainText('Not set up');
    await expect(page.getByTestId('dictation-status')).toContainText('Dictation is not set up yet');
    const row = page.locator(`[data-setting-target="api-key-${provider.id}"]`);
    await row.locator('.hit').click();
    await row.getByRole('button', { name: 'Use for cleanup', exact: true }).click();
    await expect(cleanupStep(page)).toContainText(`The text goes to ${provider.name}.`);
    await expect(speechStep(page)).toContainText('Not set up');
    await expect(page.locator('.models-body .problem')).not.toContainText('Groq');
  } finally { await restore(page, session, before); }
});

test('settling who starts one step says who starts the other one', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, {
      transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: ['openai/gpt-transcribe', 'google/gemini-3.5-flash-lite'],
      cleanup_default_model: 'openai/gpt-6-luna', cleanup_fallback_models: ['groq/qwen/qwen3.8-27b'], model_selection_mode: 'fastest',
    });
    await fakeKeys(page, ['groq', 'openai', 'google']);
    await openModels(page);
    await speechStep(page).getByRole('button', { name: /^Speech: other services/ }).click();
    const dialog = page.getByRole('dialog', { name: 'Other services for speech' });
    await expect(dialog).toContainText('Once you change this list, Groq always goes first.');
    // The message stays while more is changed in the same list.
    for (let left = 2; left; left--) await page.getByRole('dialog').getByRole('button', { name: /^Remove / }).first().click();
    await page.getByRole('button', { name: 'Done', exact: true }).click();
    await expect(notice(page)).toContainText('Verenu no longer picks the fastest service. Cleanup now starts with OpenAI.');
    await undoButton(page).click();
    await expect(speechStep(page)).toContainText('Whichever is fastest');
    await expect(cleanupStep(page)).toContainText('Whichever is fastest');
  } finally { await restore(page, session, before); }
});

test('the exact speech models start with this computer and say which languages they know', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq'], { downloaded: [] });
    await openModels(page);
    await page.locator('[data-setting-target="model-presets"] .hit').click();
    await page.getByRole('button', { name: 'Pick the exact speech model', exact: true }).click();
    const picker = page.locator('.picker-card');
    await expect(picker.locator('.model-row', { hasText: 'GigaAM v3' })).toContainText('Russian only');
    await expect(picker.locator('.model-row', { hasText: 'Parakeet V3' })).toContainText('25 languages');
    await expect(picker.locator('.model-row', { hasText: 'Whisper Large v3 Turbo' }).filter({ hasText: 'Groq' })).toHaveCount(0);
  } finally { await restore(page, session, before); }
});

test('a download that is cancelled leaves no message that it goes on', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    const state = await fakeKeys(page, ['groq'], { downloaded: [] });
    // Like the real one, a download answers as soon as it has started.
    await page.route('**/__verenu_dev/invoke', async route => {
      const { command, args } = route.request().postDataJSON();
      if (command === 'download_local_stt_model') state.fetching.add(args.modelId);
      else if (command === 'cancel_local_stt_model_download') state.fetching.delete(args.modelId);
      else return route.fallback();
      return route.fulfill({ status: 200, contentType: 'application/json', body: 'null' });
    });
    await openModels(page);
    await speechStep(page).getByRole('button', { name: /^Change the speech model/ }).click();
    await page.locator('.picker-card .row-main', { hasText: 'Parakeet V3' }).first().click();
    await expect(notice(page)).toContainText('Parakeet V3 is downloading.');
    // Speech will run here, so the switch for a backup that works offline has nothing left to offer.
    await expect(page.locator('[data-setting-target="models-offline"]')).toContainText('After this download, speech works offline. Cleanup still needs internet.');
    await speechStep(page).getByRole('button', { name: /^Change the speech model/ }).click();
    const row = page.locator('.picker-card .model-row', { hasText: 'Parakeet V3' }).first();
    await row.getByTestId('cancel-model-download').click();
    await expect(row.getByTestId('download-model')).toBeVisible();
    await expect(row.locator('.row-main')).toBeFocused();
    await page.keyboard.press('Escape');
    // Well before it would go away by itself.
    await expect(notice(page)).toHaveCount(0, { timeout: 3_000 });
    await expect(speechStep(page)).not.toContainText('until Parakeet V3');
  } finally { await restore(page, session, before); }
});

test('the keyboard stays with a model whose button changes, and a choice says who it replaced', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq', 'openai']);
    await openModels(page);
    const change = speechStep(page).getByRole('button', { name: /^Change the speech model/ });
    await change.click();
    const row = page.locator('.picker-card .model-row', { hasText: 'GPT Transcribe' }).first();
    for (const button of ['Add as backup', 'Remove']) {
      await row.hover();
      await row.getByRole('button', { name: button, exact: true }).click();
      await expect(row.locator('.row-main')).toBeFocused();
    }
    await page.keyboard.press('Escape');
    await expect(page.locator('.picker-card')).toHaveCount(0);
    await change.click();
    await row.locator('.row-main').click();
    await expect(notice(page)).toContainText('Speech now uses GPT Transcribe from OpenAI. Groq is no longer used for speech.');
    await expect(page.locator('[data-setting-target="api-key-groq"]')).toContainText('Does cleanup');
  } finally { await restore(page, session, before); }
});

test('a prompt that was changed is not thrown away without asking', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq']);
    await openModels(page);
    const edit = cleanupStep(page).getByRole('button', { name: /^Edit prompt/ });
    const prompt = page.getByRole('dialog', { name: 'Edit cleanup prompt' }).getByRole('textbox');
    await edit.click();
    await expect(prompt).not.toHaveValue('');
    // Nothing was typed, so there is nothing to ask.
    await prompt.press('Escape');
    await expect(prompt).toHaveCount(0);
    await edit.click();
    await expect(prompt).not.toHaveValue('');
    await prompt.press('End');
    await prompt.pressSequentially(' Made-up words.');
    await prompt.press('Escape');
    const ask = page.getByRole('dialog', { name: 'Close without saving?' });
    await expect(ask).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(ask).toHaveCount(0);
    await expect(prompt).toHaveValue(/Made-up words\./);
    await expect(prompt).toBeFocused();
    await prompt.press('Escape');
    await ask.getByRole('button', { name: 'Discard changes', exact: true }).click();
    await expect(prompt).toHaveCount(0);
    await expect(edit).toBeFocused();
  } finally { await restore(page, session, before); }
});

test('Escape does not throw away a key that was pasted', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq']);
    await openModels(page);
    await page.getByRole('button', { name: 'Connect OpenAI', exact: true }).click();
    const field = page.getByRole('textbox', { name: /OpenAI/ });
    await field.fill('made-up');
    await page.getByRole('button', { name: 'Show the key', exact: true }).click();
    await page.keyboard.press('Escape');
    await expect(field).toHaveValue('made-up');
    await expect(page.getByRole('heading', { name: 'Models & providers', exact: true })).toBeVisible();
    // An empty field has nothing to lose, so Escape leaves as it does everywhere in Settings.
    await field.fill('');
    await page.getByRole('button', { name: 'Hide the key', exact: true }).click();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('heading', { name: 'Models & providers', exact: true })).toBeHidden();
  } finally { await restore(page, session, before); }
});

test('taking this computer out of the backups says that dictation stops working offline', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { transcription_default_model: 'groq/whisper-large-v3-turbo', transcription_fallback_models: ['openai/gpt-transcribe', 'local/parakeet-v3'], cleanup_default_model: 'groq/qwen/qwen3.8-27b' });
    await fakeKeys(page, ['groq', 'openai'], { downloaded: ['parakeet-v3'] });
    await openModels(page);
    const offline = page.getByRole('switch', { name: 'Keep working offline' });
    await expect(offline).toBeChecked();
    await speechStep(page).getByRole('button', { name: /^Speech: 2 backups/ }).click();
    const dialog = page.getByRole('dialog', { name: 'Backups for speech' });
    await dialog.getByRole('button', { name: /^Remove .*GPT Transcribe.* from the backups/ }).click();
    await expect(notice(page)).toHaveCount(0);
    await dialog.getByRole('button', { name: /^Remove .*Parakeet.* from the backups/ }).click();
    await expect(notice(page)).toContainText('Dictation no longer works offline.');
    await expect(dialog).toContainText('No backups. If Groq does not answer, dictation stops.');
    await dialog.getByRole('button', { name: 'Done', exact: true }).click();
    await expect(offline).not.toBeChecked();
  } finally { await restore(page, session, before); }
});
