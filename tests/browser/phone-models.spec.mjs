import { test, expect, androidPhone, openModels as open, phoneBack } from './fixtures.mjs';
import { fakeKeys, held, provider, setup } from './models.mjs';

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

const GROQ = { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' };
const fastestSwitch = page => page.getByRole('switch', { name: 'Pick the fastest service', exact: true });
/** One of the saved settings, or several in a list. */
const savedIn = session => async (...wanted) => {
  const all = await session.invoke('get_all_settings');
  return wanted.length === 1 ? all[wanted[0]] : wanted.map(key => all[key]);
};

test('choosing a service names it in the status line, and its level can change', async ({ page, session }, testInfo) => {
  const saved = savedIn(session);
  await session.save({ custom_providers: [provider], transcription_default_model: GROQ.transcription_default_model, advanced_model_ui: false });
  await openModels(page);

  const status = page.getByTestId('dictation-status');
  await use(page, provider.id, provider.name);
  await expect.poll(() => saved('transcription_default_model')).toContain(provider.id);
  // The endpoint has an address on this computer, but it may pass on what it gets.
  await expect(status).toContainText(`${provider.name} writes your words.`);
  await expect(status).not.toContainText(/stays on this computer|private|offline/);
  await expect(status).toContainText(`Switched to ${provider.name}.`);
  await expect(rowOf(page, provider.id)).toContainText('In use');

  const quality = page.getByRole('radiogroup', { name: 'Speed or quality' }).getByRole('radio', { name: 'Quality', exact: true });
  await quality.click();
  await expect.poll(() => saved('dual_transcription_enabled')).toBe(true);
  await expect(quality).toBeChecked();
  await openModels(page);
  await openRow(page, provider.id);
  await expect(quality).toBeChecked();
  await page.screenshot({ path: testInfo.outputPath('models-service.png') });
});

test('Undo puts the previous models back', async ({ page, session }) => {
  const saved = savedIn(session);
  await session.save({ custom_providers: [provider], transcription_default_model: GROQ.transcription_default_model });
  await openModels(page);
  await use(page, provider.id, provider.name);
  await expect.poll(() => saved('transcription_default_model')).toContain(provider.id);
  await undoButton(page).click();
  await expect.poll(() => saved('transcription_default_model')).toBe(GROQ.transcription_default_model);
});

test('"Connect and use" switches to that service once its key is saved', async ({ page, session }) => {
  await session.save({ custom_providers: [], ...GROQ, transcription_fallback_models: [] });
  await fakeKeys(page, []);
  await openModels(page);
  const row = await openRow(page, 'openai');
  await row.getByLabel('OpenAI API key', { exact: true }).fill('not-a-real-key');
  await row.getByRole('button', { name: 'Connect and use OpenAI', exact: true }).click();
  await expect.poll(() => savedIn(session)('transcription_default_model')).toMatch(/^openai\//);
  await expect(row).toContainText('In use');
});

test('retired OpenAI speech models are saved as gpt-transcribe', async ({ page, session }) => {
  const load = async (main, backups) => {
    await session.save({ custom_providers: [], transcription_default_model: main, transcription_fallback_models: backups, dual_transcription_enabled: true, model_selection_mode: 'manual' });
    await openModels(page);
  };
  const saved = () => savedIn(session)('transcription_default_model', 'transcription_fallback_models', 'dual_transcription_enabled');
  await fakeKeys(page, ['groq', 'openai']);
  await load('openai/gpt-4o-transcribe', ['openai/gpt-4o-mini-transcribe-2025-12-15']);
  await expect.poll(saved).toEqual(['openai/gpt-transcribe', [], false]);
  await load('groq/whisper-large-v3', ['openai/whisper-1']);
  await expect.poll(saved).toEqual(['groq/whisper-large-v3', ['openai/gpt-transcribe'], true]);
  // Older settings name the provider and model separately.
  for (const [provider, model, moved] of [['openai', 'whisper-1', 'openai/gpt-transcribe'], ['groq', 'whisper-large-v3', 'groq/whisper-large-v3']]) {
    await session.save({ transcription_provider: provider, transcription_model: model });
    await load(null, []);
    await expect.poll(async () => (await saved())[0]).toBe(moved);
  }
});

test('fixing the order keeps the exact models and backups', async ({ page, session }) => {
  const chosen = {
    transcription_default_model: 'groq/whisper-large-v3', transcription_fallback_models: ['openai/gpt-transcribe', 'groq/whisper-large-v3-turbo'],
    cleanup_default_model: 'openai/gpt-6-luna', cleanup_fallback_models: ['groq/qwen/qwen3.8-27b'],
  };
  await setup(session, { ...chosen, model_selection_mode: 'fastest', advanced_model_ui: true });
  await fakeKeys(page, ['groq', 'openai']);
  await openModels(page);
  const fastest = fastestSwitch(page);
  await expect(fastest).toBeChecked();
  await fastest.click();
  await expect.poll(() => savedIn(session)('model_selection_mode', ...Object.keys(chosen))).toEqual(['manual', ...Object.values(chosen)]);
  await expect(fastest).not.toBeChecked();
});

test('a choice that could not be saved goes back and says so', async ({ page, session }) => {
  await setup(session, GROQ);
  const state = await fakeKeys(page, ['groq', 'openai']);
  await openModels(page);
  await expect(rowOf(page, 'groq')).toContainText('In use');
  state.failSaves = true;
  await use(page, 'openai', 'OpenAI');
  await expect(page.getByTestId('dictation-status')).toContainText('Could not save this choice');
  await expect(rowOf(page, 'groq')).toContainText('In use');
  await expect(rowOf(page, 'openai')).not.toContainText('In use');
  state.failSaves = false;
  await use(page, 'openai', 'OpenAI');
  await expect.poll(() => savedIn(session)('transcription_default_model')).toMatch(/^openai\//);
  await expect(page.getByTestId('dictation-status')).not.toContainText('Could not save');
});

test('an on-device model that is not downloaded stays chosen, and the page offers to get it', async ({ page, session }) => {
  const { id } = (await session.invoke('list_local_stt_models')).find(model => !model.is_downloaded && model.install_kind !== 'system_managed');
  const chosen = { transcription_default_model: `local/${id}`, transcription_fallback_models: [GROQ.transcription_default_model] };
  await session.save({ custom_providers: [], ...chosen, cleanup_enabled: false, model_selection_mode: 'manual' });
  await fakeKeys(page, ['groq']);
  await openModels(page);
  await expect(page.getByTestId('dictation-status').getByRole('button', { name: 'Download it', exact: true })).toBeVisible();
  await expect(page.getByTestId('dictation-status')).toContainText('For now, Groq does it instead.');
  // The page used to replace a missing model a moment after it opened.
  await page.waitForTimeout(1500);
  expect(await savedIn(session)(...Object.keys(chosen))).toEqual(Object.values(chosen));
});

test('choices made while the offline backup downloads are kept', async ({ page, session }) => {
  const saved = savedIn(session);
  await setup(session, { ...GROQ, transcription_fallback_models: ['openai/gpt-transcribe'] });
  const state = await fakeKeys(page, ['groq', 'openai'], { downloaded: [] });
  const download = held(page);
  state.downloading = download.wait;
  await openModels(page);
  await page.getByRole('switch', { name: 'Keep working offline', exact: true }).click();
  await (await openRow(page, 'openai')).getByRole('button', { name: 'Stop using as backup', exact: true }).click();
  await expect.poll(() => saved('transcription_fallback_models')).toEqual([]);
  download.release();
  await expect.poll(() => saved('transcription_default_model', 'transcription_fallback_models', 'cleanup_fallback_models'))
    .toEqual([GROQ.transcription_default_model, ['local/parakeet-v3'], ['local/qwen2.5-1.5b-instruct']]);
});

for (const leave of ['another settings page', 'the app itself']) {
  test(`a download is still used after going to ${leave}`, async ({ page, session }) => {
    const app = leave === 'the app itself';
    await setup(session, GROQ);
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
    await expect.poll(() => savedIn(session)('transcription_default_model', 'transcription_fallback_models'))
      .toEqual(app ? ['local/parakeet-v3', []] : [GROQ.transcription_default_model, ['local/parakeet-v3']]);
  });
}

test('Undo goes away once something else is changed', async ({ page, session }) => {
  await setup(session, GROQ);
  await fakeKeys(page, ['groq', 'openai', 'google']);
  await openModels(page);
  await use(page, 'openai', 'OpenAI');
  await expect(undoButton(page)).toBeVisible();
  await (await openRow(page, 'google')).getByRole('button', { name: 'Stop using as backup', exact: true }).click();
  await expect(undoButton(page)).toHaveCount(0);
});

test('the fastest switch stays while only cleanup has services to pick from', async ({ page, session }) => {
  const fastest = fastestSwitch(page);
  await fakeKeys(page, ['groq', 'google'], { downloaded: ['parakeet-v3'] });
  // It also stays when speech runs here.
  for (const speech of [{ transcription_fallback_models: ['openai/gpt-transcribe'] }, { transcription_default_model: 'local/parakeet-v3' }]) {
    await setup(session, { ...GROQ, ...speech, cleanup_fallback_models: ['google/gemini-3.5-flash-lite'], model_selection_mode: 'fastest', advanced_model_ui: true });
    await openModels(page);
    await expect(fastest).toBeChecked();
    await fastest.click();
    await expect.poll(() => savedIn(session)('model_selection_mode')).toBe('manual');
    await expect(fastest).not.toBeChecked();
  }
});
