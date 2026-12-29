import { test, expect, openModels as open } from './fixtures.mjs';
import { fakeKeys, held, provider, restore, setup } from './models.mjs';

/** The desktop Models & providers page: automatic first, with every exact choice under Advanced options. */

const ME = { transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' };
/** What the picker makes of a Groq, Gemini and OpenAI key while price matters most. */
const PICKED = {
  ...ME, transcription_fallback_models: ['google/gemini-3.5-flash-lite', 'groq/whisper-large-v3', 'openai/gpt-transcribe'],
  cleanup_default_model: 'openai/gpt-6-luna', cleanup_fallback_models: ['google/gemini-3.5-flash-lite', 'groq/qwen/qwen3.8-27b'],
};
const THREE = ['groq', 'google', 'openai'];

const row = (page, id) => page.locator(`[data-row="${id}"]`);
const role = (page, id) => row(page, id).locator('.role');
const undo = page => page.locator('.notices').getByRole('button', { name: 'Undo', exact: true });
const notices = page => page.locator('.notices');
const advanced = page => page.getByRole('button', { name: 'Advanced options', exact: true });
const priority = (page, name) => page.getByRole('radiogroup', { name: 'Priority' }).getByRole('radio', { name, exact: true });
const step = (page, name) => page.locator(`.tile-${name}`);
const menuOf = (page, name) => page.getByRole('menu', { name: `${name} model`, exact: true });
const overflows = page => page.evaluate(() => document.documentElement.scrollWidth > innerWidth);

/** One test: made-up settings and keys, the page open, and everything put back at the end. */
function flow(name, { settings = {}, keyed = THREE, ...options }, work) {
  test(name, async ({ page, session }, testInfo) => {
    const before = await session.invoke('get_all_settings');
    const saved = async (...wanted) => {
      const all = await session.invoke('get_all_settings');
      return wanted.length === 1 ? all[wanted[0]] : wanted.map(key => all[key]);
    };
    try {
      await setup(session, { ...ME, ...settings });
      const state = await fakeKeys(page, keyed, options);
      const openModels = async () => { await page.reload(); await open(page); };
      await openModels();
      await work({ page, session, testInfo, state, saved, openModels });
    } finally { await restore(page, session, before); }
  });
}
const speech = saved => async () => { const [main, backups] = await saved('transcription_default_model', 'transcription_fallback_models'); return [main, ...backups]; };
const cleanup = saved => async () => { const [main, backups] = await saved('cleanup_default_model', 'cleanup_fallback_models'); return [main, ...backups]; };

flow('every row says what it does now, and the page fits', { settings: PICKED }, async ({ page, testInfo }) => {
  await expect(row(page, 'groq')).toContainText('Speech');
  await expect(row(page, 'groq')).toContainText('Whisper Large v3 Turbo');
  await expect(row(page, 'openai')).toContainText('Cleanup');
  await expect(row(page, 'openai')).toContainText('GPT-6 Luna');
  await expect(row(page, 'google')).toContainText('Backup');
  await expect(role(page, 'google')).toHaveCount(0);
  await expect(advanced(page)).toHaveAttribute('aria-expanded', 'false');
  await expect(page.locator('.models-body')).not.toContainText('$');
  expect(await overflows(page)).toBe(false);
  await page.screenshot({ path: testInfo.outputPath('models-page.png') });
  await advanced(page).click();
  await expect(step(page, 'transcription')).toContainText('Automatic');
  await expect(step(page, 'transcription')).toContainText('3 backups');
  expect(await overflows(page)).toBe(false);
  await page.screenshot({ path: testInfo.outputPath('models-advanced.png') });
});

flow('Priority picks from every provider, and is still there after a reload', { settings: PICKED, keyed: ['groq', 'openai', 'xai'] }, async ({ page, saved, openModels }) => {
  await page.getByRole('button', { name: 'Back to automatic', exact: true }).click();
  await expect(priority(page, 'Balanced')).toBeChecked();
  await priority(page, 'Accuracy').click();
  await expect.poll(async () => (await speech(saved)())[0]).toBe('xai/grok-voice-transcribe-2.0');
  await expect(role(page, 'xai')).toContainText('Speech');
  await expect(role(page, 'groq')).toHaveCount(0);
  // Backups go from the cheapest to the most expensive, whatever the priority is.
  await expect.poll(speech(saved)).toEqual(['xai/grok-voice-transcribe-2.0', 'groq/whisper-large-v3-turbo', 'groq/whisper-large-v3', 'openai/gpt-transcribe']);
  // Balanced picks the same speech models, so they do not show that this choice was saved.
  await expect.poll(async () => (await saved('model_picker'))?.priority).toBe('accuracy');
  await openModels();
  await expect(priority(page, 'Accuracy')).toBeChecked();
  await priority(page, 'Balanced').click();
  await expect.poll(async () => (await speech(saved)())[0]).toBe('xai/grok-voice-transcribe-2.0');
  await priority(page, 'Price').click();
  await expect.poll(async () => (await speech(saved)())[0]).toBe('groq/whisper-large-v3-turbo');
  expect((await cleanup(saved)())[0]).toBe('openai/gpt-6-luna');
});

flow('an order from before this page is left alone until someone asks for the automatic one', {
  settings: { transcription_default_model: 'openai/gpt-transcribe', transcription_fallback_models: ['groq/whisper-large-v3'], cleanup_default_model: 'openai/gpt-6.1-terra' },
}, async ({ page, saved }) => {
  const mine = ['openai/gpt-transcribe', 'groq/whisper-large-v3'];
  await expect(role(page, 'openai')).toHaveCount(2);
  await expect(page.getByRole('radiogroup', { name: 'Priority' }).getByRole('radio', { checked: true })).toHaveCount(0);
  await page.waitForTimeout(800);
  expect(await speech(saved)()).toEqual(mine);
  expect(await saved('model_picker')).toBeNull();
  await page.getByRole('button', { name: 'Back to automatic', exact: true }).click();
  await expect.poll(async () => (await cleanup(saved)())[0]).toBe('openai/gpt-6-luna');
  await expect(priority(page, 'Balanced')).toBeChecked();
  await undo(page).click();
  await expect.poll(speech(saved)).toEqual(mine);
  expect((await cleanup(saved)())[0]).toBe('openai/gpt-6.1-terra');
});

flow('changing one thing leaves the other step as it was, also after a reload', { settings: { ...ME, transcription_default_model: 'groq/whisper-large-v3', advanced_model_ui: true }, keyed: ['groq'] }, async ({ page, saved, openModels }) => {
  await expect(priority(page, 'Balanced')).toBeChecked();
  await step(page, 'cleanup').getByRole('button', { name: /^Cleanup model/ }).click();
  await menuOf(page, 'Cleanup').getByRole('menuitemradio', { name: 'Off', exact: true }).click();
  await expect.poll(() => saved('cleanup_enabled')).toBe(false);
  for (let visit = 0; visit < 2; visit += 1) {
    await openModels();
    await expect(role(page, 'groq')).toContainText('Whisper Large v3');
    await page.waitForTimeout(600);
    expect(await speech(saved)()).toEqual(['groq/whisper-large-v3']);
  }
});

flow('the keyboard stays on the page after Back to automatic', { settings: { ...PICKED, transcription_default_model: 'openai/gpt-transcribe', transcription_fallback_models: [] } }, async ({ page }) => {
  await page.getByRole('button', { name: 'Back to automatic', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('button', { name: 'Back to automatic', exact: true })).toHaveCount(0);
  await expect(advanced(page)).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(advanced(page)).toHaveAttribute('aria-expanded', 'true');
});

flow('Undo only takes back the last change', { settings: { ...PICKED, advanced_model_ui: true } }, async ({ page, saved }) => {
  await step(page, 'transcription').getByRole('button', { name: /^Speech model/ }).click();
  await menuOf(page, 'Speech').getByRole('menuitemradio', { name: 'GPT Transcribe', exact: true }).click();
  await expect(step(page, 'transcription').getByRole('button', { name: /^Speech model/ })).toContainText('GPT Transcribe');
  await page.getByRole('button', { name: 'Back to automatic', exact: true }).click();
  await expect(undo(page)).toBeVisible();
  await priority(page, 'Accuracy').click();
  await expect(undo(page)).toHaveCount(0);
  await expect.poll(async () => (await speech(saved)())[0]).toBe('groq/whisper-large-v3');
});

flow('Advanced options pick an exact model and its backups, with the mouse or the keyboard', { settings: PICKED }, async ({ page, saved, openModels, testInfo }) => {
  await advanced(page).click();
  await expect.poll(() => saved('advanced_model_ui')).toBe(true);
  await openModels();
  await expect(advanced(page)).toHaveAttribute('aria-expanded', 'true');

  const trigger = step(page, 'transcription').getByRole('button', { name: /^Speech model/ });
  await trigger.click();
  const menu = menuOf(page, 'Speech');
  await expect(menu.getByRole('group')).toHaveCount(3);
  await expect(menu.getByRole('menuitemradio', { name: /^Automatic/ })).toBeChecked();
  await expect(menu.getByRole('menuitemradio', { name: /^Automatic/ })).toBeFocused();
  await page.screenshot({ path: testInfo.outputPath('models-menu.png') });
  // A backup stays in the list, so more than one can be set before the menu closes.
  await menu.getByRole('menuitemcheckbox', { name: 'Use Whisper Large v3 as a backup', exact: true }).click();
  await expect(menu).toBeVisible();
  await expect.poll(speech(saved)).toEqual(['groq/whisper-large-v3-turbo', 'google/gemini-3.5-flash-lite', 'openai/gpt-transcribe']);

  await page.keyboard.press('ArrowLeft');
  await expect(menu.getByRole('menuitemradio', { name: 'Whisper Large v3', exact: true })).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(menu.getByRole('menuitemcheckbox', { name: 'Use Whisper Large v3 as a backup', exact: true })).toBeFocused();
  await page.keyboard.press('Enter');
  await expect.poll(async () => (await speech(saved)()).length).toBe(4);
  await page.keyboard.press('ArrowLeft');
  await page.keyboard.press('Enter');
  await expect(menu).toHaveCount(0);
  await expect(trigger).toBeFocused();
  await expect(trigger).toContainText('Whisper Large v3');
  await expect.poll(async () => (await speech(saved)())[0]).toBe('groq/whisper-large-v3');
  await expect(page.getByRole('radiogroup', { name: 'Priority' }).getByRole('radio', { checked: true })).toHaveCount(0);

  await trigger.click();
  await page.keyboard.press('Escape');
  await expect(menu).toHaveCount(0);
  await expect(trigger).toBeFocused();
});

flow('a model can be typed, and cleanup can be turned off and on', { settings: { ...PICKED, advanced_model_ui: true } }, async ({ page, saved }) => {
  const trigger = step(page, 'cleanup').getByRole('button', { name: /^Cleanup model/ });
  await trigger.click();
  await page.getByRole('textbox', { name: 'Cleanup model ID' }).fill('gpt-made-up');
  await page.keyboard.press('Enter');
  await expect.poll(async () => (await cleanup(saved)())[0]).toBe('openai/gpt-made-up');
  await expect(trigger).toContainText('gpt-made-up');
  await trigger.click();
  await menuOf(page, 'Cleanup').getByRole('menuitemradio', { name: 'Off', exact: true }).click();
  await expect.poll(() => saved('cleanup_enabled')).toBe(false);
  await expect(role(page, 'openai')).toHaveCount(0);
  await trigger.click();
  await menuOf(page, 'Cleanup').getByRole('menuitemradio', { name: /^Automatic/ }).click();
  await expect.poll(() => saved('cleanup_enabled')).toBe(true);
  await expect.poll(async () => (await cleanup(saved)())[0]).toBe('openai/gpt-6-luna');
});

flow('a pasted key says where it is from and connects by itself', { settings: ME, keyed: ['groq'] }, async ({ page, state, saved, testInfo }) => {
  await row(page, 'add').click();
  const dialog = page.getByRole('dialog', { name: 'Add provider' });
  const field = dialog.locator('input');
  await expect(field).toBeFocused();
  await expect(field).toHaveAttribute('type', 'password');
  await expect(dialog.getByRole('button', { name: /^Groq/ })).toBeDisabled();
  await page.screenshot({ path: testInfo.outputPath('add-provider.png') });

  // Many providers have keys like this one, so the page asks, and nothing is sent before the answer.
  await field.fill('sk-not-a-real-key');
  await expect(dialog.getByRole('status')).toHaveText('Which provider is this key from?');
  await page.screenshot({ path: testInfo.outputPath('add-provider-asks.png') });
  await field.press('Enter');
  await expect(dialog.getByRole('alert')).toHaveText('Which provider is this key from?');
  expect(state.checked).toEqual([]);
  state.validity = { status: 'invalid', message: 'OpenAI did not accept this key.' };
  await dialog.getByRole('button', { name: /^OpenAI/ }).click();
  await expect(dialog.getByRole('alert')).toHaveText('OpenAI did not accept this key.');
  expect(state.checked).toEqual(['openai']);
  await expect(field).toBeFocused();
  expect([...state.keyed]).toEqual(['groq']);

  state.validity = { status: 'valid', message: '' };
  await field.fill('');
  await field.fill('sk-proj-another-made-up-key');
  await expect(dialog).toHaveCount(0);
  await expect(role(page, 'openai')).toContainText('Cleanup');
  await expect.poll(cleanup(saved)).toEqual(['openai/gpt-6-luna', 'groq/qwen/qwen3.8-27b']);
  await expect.poll(async () => (await speech(saved)())[0]).toBe('groq/whisper-large-v3-turbo');
});

flow('with nothing connected the page leads to a free key', { settings: ME, keyed: [], downloaded: [] }, async ({ page, state, testInfo }) => {
  await expect(page.getByRole('radiogroup', { name: 'Priority' })).toHaveCount(0);
  await expect(row(page, 'groq')).toContainText('Free');
  await expect(page.locator('.models-body')).toContainText('Connect a provider to dictate');
  await page.screenshot({ path: testInfo.outputPath('models-empty.png') });
  await row(page, 'add').click();
  const dialog = page.getByRole('dialog', { name: 'Add provider' });
  const check = held(page);
  state.validating = check.wait;
  await dialog.locator('input').fill('gsk_not-a-real-key');
  await expect(dialog.getByRole('status')).toHaveText('Checking…');
  // A key that is being checked is not thrown away.
  await page.keyboard.press('Escape');
  await expect(dialog).toBeVisible();
  check.release();
  await expect(dialog).toHaveCount(0);
  await expect(role(page, 'groq')).toHaveCount(2);
  await expect(page.getByRole('radiogroup', { name: 'Priority' })).toBeVisible();
});

flow('a key can be replaced with one of the same provider, and a provider can be removed', { settings: PICKED }, async ({ page, state, saved }) => {
  await row(page, 'google').getByRole('button', { name: /^Gemini/ }).click();
  let dialog = page.getByRole('dialog', { name: 'Gemini', exact: true });
  await dialog.getByRole('button', { name: 'Replace key', exact: true }).click();
  dialog = page.getByRole('dialog', { name: 'Replace Gemini key' });
  await dialog.locator('input').fill('gsk_not-a-real-key');
  await expect(dialog.getByRole('alert')).toHaveText('This key is from Groq.');
  await dialog.locator('input').fill('');
  await dialog.locator('input').fill('AIza-not-a-real-key');
  await expect(dialog).toHaveCount(0);
  await expect(notices(page)).toContainText('New Gemini key saved.');

  await row(page, 'google').getByRole('button', { name: /^Gemini/ }).click();
  await page.getByRole('dialog', { name: 'Gemini', exact: true }).getByRole('button', { name: 'Remove', exact: true }).click();
  dialog = page.getByRole('dialog', { name: 'Remove Gemini?' });
  await dialog.getByRole('button', { name: 'Remove', exact: true }).click();
  await expect(row(page, 'google')).toHaveCount(0);
  await expect(row(page, 'add')).toBeFocused();
  expect(state.keyed.has('google')).toBe(false);
  await expect.poll(speech(saved)).toEqual(['groq/whisper-large-v3-turbo', 'groq/whisper-large-v3', 'openai/gpt-transcribe']);
});

const MADE_UP = Array.from({ length: 650 }, (_, index) => `made-up/model-${index}`);
const HOUR_AGO = Date.now() - 3600_000;
flow('any model of OpenRouter can be added, used and taken out again', {
  // Saved before the page opens. An open page may still be saving its own lists over it.
  settings: { ...ME, provider_model_cache: { openrouter: {
    ids: MADE_UP, everSeen: MADE_UP, lastSuccessAt: HOUR_AGO, lastAttemptAt: HOUR_AGO, lastError: null, missing: {}, warning: null,
    metadata: Object.fromEntries(MADE_UP.map((id, index) => [id, { label: `Made-up ${index}`, tasks: ['cleanup'] }])),
  } } },
  keyed: ['groq', 'openrouter'],
}, async ({ page, state, saved, testInfo }) => {
  const asked = state.catalogs;
  await row(page, 'openrouter').getByRole('button', { name: /^OpenRouter/ }).click();
  const dialog = page.getByRole('dialog', { name: 'OpenRouter' });
  // Opening it asks for a fresh list. That fails here, and the list from before still works.
  await expect.poll(() => state.catalogs).toBeGreaterThan(asked);
  const search = dialog.getByRole('textbox', { name: 'Add a model from OpenRouter' });
  await expect(search).toBeFocused();
  await search.fill('made-up');
  await expect(dialog.getByRole('button', { name: /^Add Made-up/ })).toHaveCount(40);
  await search.fill('model-499');
  await expect(dialog.getByRole('button', { name: /^Add Made-up/ })).toHaveCount(1);
  await search.press('Enter');
  await expect(dialog.getByRole('listitem').first()).toContainText('Made-up 499');
  await page.screenshot({ path: testInfo.outputPath('provider-models.png') });
  // It is a backup until someone wants it first.
  await expect.poll(async () => (await cleanup(saved)()).slice(1)).toContain('openrouter/made-up/model-499');
  await notices(page).getByRole('button', { name: 'Use it now', exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await expect.poll(async () => (await cleanup(saved)())[0]).toBe('openrouter/made-up/model-499');
  await expect(role(page, 'openrouter')).toContainText('Made-up 499');

  await row(page, 'openrouter').getByRole('button', { name: /^OpenRouter/ }).click();
  await dialog.getByRole('button', { name: 'Remove Made-up 499', exact: true }).click();
  await expect.poll(async () => (await cleanup(saved)()).includes('openrouter/made-up/model-499')).toBe(false);
  await expect.poll(async () => (await saved('cleanup_models_by_provider')).openrouter).not.toContain('made-up/model-499');
});

flow('retired OpenAI speech models are saved as gpt-transcribe', {
  settings: { transcription_default_model: 'openai/gpt-4o-transcribe', transcription_fallback_models: ['openai/gpt-4o-mini-transcribe-2025-12-15'], dual_transcription_enabled: true },
}, async ({ session, saved, openModels }) => {
  await expect.poll(speech(saved)).toEqual(['openai/gpt-transcribe']);
  expect(await saved('dual_transcription_enabled')).toBe(false);
  await setup(session, { ...ME, transcription_default_model: 'groq/whisper-large-v3', transcription_fallback_models: ['openai/whisper-1'] });
  await openModels();
  await expect.poll(speech(saved)).toEqual(['groq/whisper-large-v3', 'openai/gpt-transcribe']);
});

flow('a retired AssemblyAI model moves to its replacement and nothing else changes', {
  keyed: ['assemblyai', 'groq'],
  settings: { transcription_default_model: 'assemblyai/universal-3-5-pro', transcription_fallback_models: ['groq/whisper-large-v3', 'assemblyai/universal-2'] },
}, async ({ page, session, testInfo, saved, openModels }) => {
  const moved = ['assemblyai/assemblyai-stt-3-7', 'groq/whisper-large-v3', 'assemblyai/universal-2'];
  await expect.poll(speech(saved)).toEqual(moved);
  await expect(row(page, 'assemblyai')).toContainText('AssemblyAI-STT-3.7');
  await expect(page.locator('.models-body')).not.toContainText('3.5 Pro');
  expect(await saved('cleanup_default_model', 'model_selection_mode')).toEqual([ME.cleanup_default_model, 'manual']);
  await advanced(page).click();
  await step(page, 'transcription').getByRole('button').first().click();
  await expect(menuOf(page, 'Speech')).toContainText('AssemblyAI-STT-3.7');
  await expect(menuOf(page, 'Speech')).toContainText('Universal-2');
  await page.screenshot({ path: testInfo.outputPath('assemblyai-moved.png') });
  // Opening the page again leaves the same picks.
  await openModels();
  expect(await speech(saved)()).toEqual(moved);
  // The Sync model is offered, and only used once someone picks it.
  await step(page, 'transcription').getByRole('button').first().click();
  await menuOf(page, 'Speech').getByRole('menuitemradio', { name: 'Universal-3.6 Pro (Sync)' }).click();
  await expect.poll(async () => (await speech(saved)())[0]).toBe('assemblyai/universal-3-6-pro');
  await expect(row(page, 'assemblyai')).toContainText('Universal-3.6 Pro (Sync)');
  await page.screenshot({ path: testInfo.outputPath('assemblyai-sync.png') });
  // A retired model as a backup moves too, without appearing twice.
  await setup(session, { ...ME, transcription_default_model: 'groq/whisper-large-v3', transcription_fallback_models: ['assemblyai/universal-3-5-pro', 'assemblyai/assemblyai-stt-3-7'] });
  await openModels();
  await expect.poll(speech(saved)).toEqual(['groq/whisper-large-v3', 'assemblyai/assemblyai-stt-3-7']);
});

flow('using the fastest provider keeps the exact models', {
  settings: { transcription_default_model: 'groq/whisper-large-v3', transcription_fallback_models: ['openai/gpt-transcribe'], cleanup_default_model: 'openai/gpt-6-luna', cleanup_fallback_models: ['groq/qwen/qwen3.8-27b'], model_selection_mode: 'fastest', advanced_model_ui: true },
}, async ({ page, saved }) => {
  const fastest = page.getByRole('switch', { name: 'Use the fastest provider', exact: true });
  await expect(fastest).toBeChecked();
  // Either one may start, so both are named and neither gets a model.
  for (const id of ['groq', 'openai']) await expect(role(page, id)).toHaveCount(2);
  await fastest.click();
  await expect.poll(() => saved('model_selection_mode')).toBe('manual');
  expect(await speech(saved)()).toEqual(['groq/whisper-large-v3', 'openai/gpt-transcribe']);
  expect(await cleanup(saved)()).toEqual(['openai/gpt-6-luna', 'groq/qwen/qwen3.8-27b']);
  await fastest.click();
  await expect.poll(() => saved('model_selection_mode')).toBe('fastest');
  await expect(fastest).toBeChecked();
});

flow('an older fastest setting that sends speech online says so', {
  settings: { ...ME, transcription_default_model: 'local/parakeet-v3', transcription_fallback_models: ['groq/whisper-large-v3-turbo'], model_selection_mode: 'fastest', advanced_model_ui: true }, keyed: ['groq'], downloaded: ['parakeet-v3'],
}, async ({ page, saved }) => {
  await expect(role(page, 'groq').filter({ hasText: 'Speech' })).toHaveCount(1);
  await expect(role(page, 'local')).toHaveCount(0);
  const fastest = page.getByRole('switch', { name: 'Use the fastest provider', exact: true });
  await expect(fastest).toBeChecked();
  await fastest.click();
  await expect(role(page, 'local')).toContainText('Speech');
  await expect(fastest).toHaveCount(0);
  await expect.poll(() => saved('model_selection_mode')).toBe('manual');
  expect((await speech(saved)())[0]).toBe('local/parakeet-v3');
});

flow('a choice that could not be saved goes back and says so', { settings: PICKED }, async ({ page, state, saved }) => {
  await priority(page, 'Accuracy').click();
  await expect.poll(async () => (await speech(saved)())[0]).toBe('groq/whisper-large-v3');
  state.failSaves = true;
  await priority(page, 'Price').click();
  await expect(notices(page).getByRole('alert')).toContainText('Could not save this choice');
  await expect(priority(page, 'Accuracy')).toBeChecked();
  state.failSaves = false;
  await priority(page, 'Price').click();
  await expect.poll(async () => (await speech(saved)())[0]).toBe('groq/whisper-large-v3-turbo');
  await expect(notices(page).getByRole('alert')).toHaveCount(0);
});

flow('comparing shows what the last save really stored, and says what it costs', { settings: { ...PICKED, advanced_model_ui: true } }, async ({ page, state, saved }) => {
  const compare = page.getByRole('switch', { name: 'Compare two speech models', exact: true });
  await expect(compare).not.toBeChecked();
  const first = held(page);
  state.saving = { wait: first.wait, fail: true };
  await compare.click();
  await expect(notices(page)).toContainText('both models are billed');
  // Two choices are on their way. The first one fails, and the second one includes it.
  await priority(page, 'Accuracy').click();
  first.release();
  await expect.poll(() => saved('dual_transcription_enabled')).toBe(true);
  await expect(compare).toBeChecked();
  await expect(role(page, 'groq').or(role(page, 'openai')).filter({ hasText: 'Speech' }).first()).toBeVisible();
  state.failSaves = true;
  await compare.click();
  await expect(notices(page)).toContainText('Could not save this choice');
  await expect(compare).toBeChecked();
});

test('a chosen model that is not downloaded stays chosen, and the page offers to get it', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await setup(session, { ...ME, transcription_default_model: 'local/parakeet-v3', transcription_fallback_models: ['groq/whisper-large-v3-turbo'], cleanup_enabled: false });
    await fakeKeys(page, ['groq'], { downloaded: [] });
    await page.reload();
    await open(page);
    await expect(row(page, 'local').getByRole('button', { name: 'Download models for this computer' })).toBeVisible();
    // Until then the backup does it, and the page says so.
    await expect(role(page, 'groq')).toContainText('Speech');
    await page.waitForTimeout(1000);
    const after = await session.invoke('get_all_settings');
    expect([after.transcription_default_model, after.transcription_fallback_models]).toEqual(['local/parakeet-v3', ['groq/whisper-large-v3-turbo']]);
  } finally { await restore(page, session, before); }
});

flow('choices made while the offline backup downloads are kept', { settings: PICKED, downloaded: [] }, async ({ page, state, saved, testInfo }) => {
  const download = held(page);
  state.downloading = download.wait;
  await row(page, 'local').getByRole('button', { name: 'Download models for this computer' }).click();
  await expect(row(page, 'local').getByRole('progressbar')).toBeVisible();
  await page.screenshot({ path: testInfo.outputPath('models-downloading.png') });
  await priority(page, 'Accuracy').click();
  await expect.poll(async () => (await speech(saved)())[0]).toBe('groq/whisper-large-v3');
  download.release();
  await expect.poll(async () => { const chain = await speech(saved)(); return [chain[0], chain.at(-1)]; }).toEqual(['groq/whisper-large-v3', 'local/parakeet-v3']);
  await expect.poll(async () => (await cleanup(saved)()).at(-1)).toMatch(/^local\//);
  const toggle = page.getByRole('switch', { name: 'Use this computer as a backup' });
  await expect(toggle).toBeChecked();
  await expect(row(page, 'local')).toContainText('Offline backup');
  await toggle.click();
  await expect.poll(async () => [...await speech(saved)(), ...await cleanup(saved)()].some(id => id.startsWith('local/'))).toBe(false);
});

for (const leave of ['another settings page', 'the app itself']) {
  flow(`a download is still used after going to ${leave}`, { settings: ME, keyed: ['groq'], downloaded: [] }, async ({ page, state, saved }) => {
    const download = held(page);
    state.downloading = download.wait;
    await row(page, 'local').getByRole('button', { name: 'Download models for this computer' }).click();
    await expect(row(page, 'local').getByRole('progressbar')).toBeVisible();
    if (leave === 'the app itself') {
      await page.getByRole('button', { name: 'Back to app' }).click();
      await expect(page.locator('.settings-page')).toHaveCount(0);
    } else {
      await page.locator('[data-debug-id="settings.text"]').click();
      await expect(page.locator('[data-setting-target="text-cleanup"]')).toBeVisible();
      await page.locator('[data-debug-id="settings.models"]').click();
      await expect(row(page, 'local').getByRole('progressbar')).toBeVisible();
      await page.locator('[data-debug-id="settings.text"]').click();
    }
    download.release();
    await expect.poll(async () => (await speech(saved)()).at(-1)).toBe('local/parakeet-v3');
    expect((await speech(saved)())[0]).toBe('groq/whisper-large-v3-turbo');
  });
}

flow('a download can be stopped, and one that failed can be tried again', { settings: ME, keyed: ['groq'], downloaded: [] }, async ({ page, state, saved }) => {
  const start = row(page, 'local').getByRole('button', { name: 'Download models for this computer' });
  state.failDownload = true;
  await start.click();
  await expect(row(page, 'local')).toContainText('Download failed');
  state.failDownload = false;
  const download = held(page);
  state.downloading = download.wait;
  await expect(start).toHaveText('Try again');
  await start.click();
  await row(page, 'local').getByRole('button', { name: 'Stop the download' }).click();
  await expect(start).toBeVisible();
  await expect(row(page, 'local')).not.toContainText('Download failed');
  expect((await speech(saved)()).some(id => id.startsWith('local/'))).toBe(false);
});

flow('a speed test leaves cleanup out when cleanup is off', {
  settings: { transcription_fallback_models: ['local/parakeet-v3'], cleanup_enabled: false, advanced_model_ui: true }, keyed: ['groq'], downloaded: ['parakeet-v3'],
}, async ({ page, state }) => {
  await page.getByRole('button', { name: 'Test speed on this computer', exact: true }).click();
  await expect.poll(() => state.benchmarks).toEqual([{ speechModel: 'parakeet-v3', cleanupModel: null }]);
  await expect(page.getByText('First run 1.0 s, then 0.5 s', { exact: true })).toBeVisible();
});

flow('a key that was turned down is marked with its way out, and the backup takes over', { settings: PICKED }, async ({ page, testInfo }) => {
  await page.evaluate(async () => {
    const url = performance.getEntriesByType('resource').map(entry => entry.name).filter(name => name.includes('/dictationHealthStore.svelte.ts')).pop();
    (await import(url)).dictationHealth.refused = ['groq'];
  });
  await expect(row(page, 'groq')).toContainText('Key not accepted');
  await expect(role(page, 'groq')).toHaveCount(0);
  await expect(role(page, 'google')).toContainText('Speech');
  await page.screenshot({ path: testInfo.outputPath('models-refused.png') });
  await page.getByRole('button', { name: 'Replace key for Groq', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Replace Groq key' });
  await dialog.locator('input').fill('gsk_a-new-made-up-key');
  await expect(dialog).toHaveCount(0);
  await expect(role(page, 'groq')).toContainText('Speech');
  await expect(row(page, 'groq')).not.toContainText('Key not accepted');
});

flow('a server of your own does what it was picked for', { settings: { ...ME, custom_providers: [provider], transcription_default_model: `${provider.id}/flow-primary` }, keyed: ['groq'] }, async ({ page, session, saved }) => {
  await expect(role(page, provider.id)).toContainText('flow-primary');
  await expect(role(page, 'groq')).toContainText('Cleanup');
  await row(page, provider.id).locator('.hit').click();
  const dialog = page.getByRole('dialog', { name: provider.name });
  await expect(dialog).toContainText('127.0.0.1');
  await expect(dialog.getByRole('listitem')).toHaveCount(3);
  await dialog.getByRole('button', { name: 'Remove', exact: true }).click();
  await page.getByRole('dialog', { name: `Remove ${provider.name}?` }).getByRole('button', { name: 'Remove', exact: true }).click();
  await expect(row(page, provider.id)).toHaveCount(0);
  await expect.poll(async () => (await speech(saved)())[0]).toMatch(/^groq\//);
  expect(await session.invoke('get_setting', { key: 'custom_providers' })).toEqual([]);
  // What was picked by hand went with it, so speech is automatic again.
  await expect(page.getByRole('radiogroup', { name: 'Priority' }).getByRole('radio', { checked: true })).toHaveCount(1);
});

flow('a server that is added steps in as a backup, and the rest stays automatic', { settings: { ...ME, transcription_default_model: 'groq/whisper-large-v3' }, keyed: ['groq'] }, async ({ page, session, saved }) => {
  await row(page, 'add').click();
  await page.getByRole('dialog', { name: 'Add provider' }).getByRole('button', { name: 'More providers' }).click();
  await page.getByRole('dialog', { name: 'More providers' }).getByRole('button', { name: 'Ollama', exact: true }).click();
  await page.getByRole('button', { name: 'Add Ollama', exact: true }).click();
  await expect(notices(page)).toContainText('Ollama added.');
  const [{ id }] = await session.invoke('get_setting', { key: 'custom_providers' });
  await expect.poll(cleanup(saved)).toEqual(['groq/qwen/qwen3.8-27b', `${id}/llama3.2`]);
  await expect(row(page, id)).toContainText('Backup');
  await expect(priority(page, 'Balanced')).toBeChecked();
  await expect(page.getByRole('button', { name: 'Back to automatic', exact: true })).toHaveCount(0);
  expect((await saved('model_picker')).picked).toEqual([]);
});

flow('models that changed from outside have to be read again before anything is saved', { settings: PICKED }, async ({ page, session, saved }) => {
  await session.invoke('save_setting', { key: 'transcription_default_model', value: 'openai/gpt-transcribe' });
  await session.invoke('save_setting', { key: 'transcription_fallback_models', value: [] });
  await priority(page, 'Accuracy').click();
  const reload = page.getByRole('button', { name: 'Reload model settings', exact: true });
  await expect(reload).toBeVisible();
  await expect(page.locator('.models-body')).toHaveJSProperty('inert', true);
  expect(await speech(saved)()).toEqual(['openai/gpt-transcribe']);
  await reload.click();
  await expect(reload).toHaveCount(0);
  await expect(role(page, 'openai').filter({ hasText: 'Speech' })).toBeVisible();
});

flow('opening the page never moves it, and shows no problem that is not there', { settings: PICKED }, async ({ page, openModels }) => {
  // Looks at the page on every frame from the first one on. Before the saved settings arrive it is still invisible.
  await page.addInitScript(() => {
    const seen = window.__opening = { bad: 0, heights: [] };
    const look = () => {
      const body = document.querySelector('.models-body');
      if (body && Number(getComputedStyle(body).opacity) > 0) { seen.heights.push(body.offsetHeight); seen.bad += body.querySelectorAll('.bad').length; }
      requestAnimationFrame(look);
    };
    requestAnimationFrame(look);
  });
  await openModels();
  await expect.poll(() => page.locator('.models-body').evaluate(el => getComputedStyle(el).opacity)).toBe('1');
  await page.waitForTimeout(300);
  const seen = await page.evaluate(() => window.__opening);
  expect(seen.bad).toBe(0);
  expect(seen.heights.length).toBeGreaterThan(5);
  expect([...new Set(seen.heights)]).toHaveLength(1);
});
