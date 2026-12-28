import { test, expect, openModels } from './fixtures.mjs';

const addProvider = async (page, entry) => {
  await openModels(page);
  await page.locator('[data-row="add"]').click();
  await page.getByRole('dialog', { name: 'Add provider' }).getByRole('button', { name: entry }).click();
};
const openPicker = async (page) => {
  await addProvider(page, 'More providers');
  await expect(page.getByRole('dialog', { name: 'More providers' }).getByRole('searchbox', { name: 'Search providers' })).toBeFocused();
  // The heading changes with every step, so the rest goes by the one dialog that is left.
  await expect(page.getByRole('dialog')).toHaveCount(1);
  return page.getByRole('dialog');
};
const openOwn = async (page) => {
  await addProvider(page, 'My own server');
  await expect(page.getByRole('dialog', { name: 'My own server' })).toBeVisible();
  await expect(page.getByRole('dialog')).toHaveCount(1);
  return page.getByRole('dialog');
};
const overflows = (page) => page.evaluate(() => document.documentElement.scrollWidth > innerWidth);

/** Answers key checks here, so no test key reaches a service or the credential store. */
async function answerKeys(page, result) {
  const asked = [];
  await page.route('**/__verenu_dev/invoke', async route => {
    const { command, args } = route.request().postDataJSON();
    if (command !== 'validate_api_key' && command !== 'save_api_key') return route.fallback();
    asked.push({ command, provider: args.provider });
    await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(command === 'validate_api_key' ? result : null) });
  });
  return asked;
}

test.describe('More providers and servers of your own', () => {
  let before;
  test.beforeEach(async ({ session }) => { before = (await session.invoke('get_all_settings')).custom_providers ?? []; });
  test.afterEach(async ({ session }) => { await session.invoke('save_setting', { key: 'custom_providers', value: before }); });

  test('lists providers by what they do, and search finds one', async ({ page }) => {
    const dialog = await openPicker(page);
    for (const heading of ['Speech', 'On your own computer', 'Cleanup only']) await expect(dialog.getByRole('heading', { name: heading, exact: true })).toBeVisible();
    await expect(dialog.getByRole('button', { name: 'Groq', exact: true })).toHaveCount(0);
    const search = dialog.getByRole('searchbox');
    await search.fill('nothing like this');
    await expect(dialog.getByRole('status')).toContainText('Nothing matches');
    await search.fill('ollama');
    await expect(dialog.getByRole('button', { name: 'Mistral', exact: true })).toHaveCount(0);
    await search.press('Enter');
    await expect(dialog.getByRole('heading', { name: 'Add Ollama' })).toBeVisible();
    await dialog.getByRole('button', { name: 'Back to the list' }).click();
    await expect(search).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
  });

  test('adds a local app without a key', async ({ page, session }) => {
    const dialog = await openPicker(page);
    await dialog.getByRole('button', { name: 'Ollama', exact: true }).click();
    await expect(dialog.getByLabel('Address')).toHaveValue('http://localhost:11434/v1');
    await expect(dialog.getByLabel('API key', { exact: true })).toHaveCount(0);
    await dialog.getByRole('button', { name: 'Add Ollama' }).click();
    await expect(dialog).toHaveCount(0);
    await expect(page.getByRole('status').filter({ hasText: 'Ollama added.' })).toBeVisible();
    const saved = (await session.invoke('get_all_settings')).custom_providers.find(item => item.name === 'Ollama');
    expect(saved).toMatchObject({ requires_key: false, supports_transcription: false, supports_cleanup: true, cleanup_models: ['llama3.2'] });
    await page.locator(`[data-row="${saved.id}"] .hit`).click();
    await expect(page.getByRole('dialog', { name: 'Ollama', exact: true }).getByRole('button', { name: 'Edit', exact: true })).toBeVisible();
  });

  test('a rejected key adds nothing, and the reason sits under the key', async ({ page, session }) => {
    const asked = await answerKeys(page, { status: 'invalid', message: 'Mistral did not accept this key.' });
    const dialog = await openPicker(page);
    await dialog.getByRole('button', { name: 'Mistral', exact: true }).click();
    const connect = dialog.getByRole('button', { name: 'Connect Mistral' });
    await expect(connect).toBeDisabled();
    const key = dialog.getByLabel('API key', { exact: true });
    await expect(key).toBeFocused();
    await key.fill('synthetic-key');
    await connect.click();
    await expect(dialog.getByText('Mistral did not accept this key.', { exact: true })).toBeVisible();
    await expect(key).toHaveAttribute('aria-invalid', 'true');
    await expect(key).toBeFocused();
    expect(asked.map(item => item.command)).toEqual(['validate_api_key']);
    expect((await session.invoke('get_all_settings')).custom_providers ?? []).toHaveLength(before.length);
    await key.fill('another-key');
    await expect(key).not.toHaveAttribute('aria-invalid', 'true');
  });

  test('a key that could not be checked is saved and says so', async ({ page, session }) => {
    const asked = await answerKeys(page, { status: 'unknown', message: '' });
    const dialog = await openPicker(page);
    await dialog.getByRole('button', { name: 'Cloudflare', exact: true }).click();
    await dialog.getByLabel('API key', { exact: true }).fill('synthetic-key');
    await dialog.getByRole('button', { name: 'Connect Cloudflare' }).click();
    await expect(dialog.getByText('Enter your account ID.')).toBeVisible();
    await dialog.getByLabel('Account ID').fill('abc123');
    await dialog.getByRole('button', { name: 'Connect Cloudflare' }).click();
    await expect(page.getByRole('status').filter({ hasText: 'Cloudflare added. Its key could not be checked.' })).toBeVisible();
    const saved = (await session.invoke('get_all_settings')).custom_providers.find(item => item.name === 'Cloudflare');
    expect(saved.base_url).toBe('https://api.cloudflare.com/client/v4/accounts/abc123/ai/v1');
    expect(asked).toEqual([{ command: 'validate_api_key', provider: saved.id }, { command: 'save_api_key', provider: saved.id }]);
  });

  test('a server of your own points at the field that needs attention', async ({ page, session }) => {
    const dialog = await openOwn(page);
    const add = dialog.getByRole('button', { name: 'Add provider' });
    await add.click();
    await expect(dialog.getByLabel('Name', { exact: true })).toBeFocused();
    await dialog.getByLabel('Name', { exact: true }).fill('Test server');
    await dialog.getByLabel('Address').fill('localhost');
    await add.click();
    await expect(dialog.getByLabel('Address')).toHaveAttribute('aria-invalid', 'true');
    await dialog.getByLabel('Address').fill('http://localhost:9/v1/');
    await dialog.getByRole('radio', { name: 'Speech', exact: true }).click();
    await expect(dialog.getByLabel('Cleanup model')).toHaveCount(0);
    await dialog.getByLabel('Speech model').fill('test-speech');
    await dialog.getByRole('button', { name: 'More options' }).click();
    await dialog.getByLabel('Extra headers (JSON)').fill('nope');
    await dialog.getByRole('button', { name: 'More options' }).click();
    await add.click();
    await expect(dialog.getByText('This is not valid JSON.')).toBeVisible();
    await dialog.getByLabel('Extra headers (JSON)').fill('{}');
    await add.click();
    await expect(dialog).toHaveCount(0);
    const saved = (await session.invoke('get_all_settings')).custom_providers.find(item => item.name === 'Test server');
    expect(saved).toMatchObject({ base_url: 'http://localhost:9/v1', requires_key: false, supports_cleanup: false, transcription_models: ['test-speech'] });

    const row = page.locator(`[data-row="${saved.id}"] .hit`);
    await row.click();
    await page.getByRole('dialog', { name: 'Test server', exact: true }).getByRole('button', { name: 'Edit', exact: true }).click();
    await expect(dialog.getByRole('heading', { name: 'Edit Test server' })).toBeVisible();
    await expect(dialog.getByRole('button', { name: 'Back to the list' })).toHaveCount(0);
    await dialog.getByLabel('Name', { exact: true }).fill('Renamed server');
    await dialog.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(page.getByRole('status').filter({ hasText: 'Renamed server saved.' })).toBeVisible();
    await expect(row).toBeFocused();
  });

  for (const [kind, speech, cleanup] of [['speech only', 'test-speech', ''], ['cleanup only', '', 'test-chat'], ['both', 'test-speech', 'test-chat']]) {
    test(`a server of your own needs one model of either kind: ${kind}`, async ({ page, session }) => {
      const dialog = await openOwn(page);
      await expect(dialog.getByRole('radio', { name: 'Both', exact: true })).toBeChecked();
      await dialog.getByLabel('Name', { exact: true }).fill('One model');
      await dialog.getByLabel('Address').fill('http://localhost:9/v1');
      if (speech) await dialog.getByLabel('Speech model').fill(speech);
      if (cleanup) await dialog.getByLabel('Cleanup model').fill(cleanup);
      await dialog.getByRole('button', { name: 'Add provider' }).click();
      await expect(dialog).toHaveCount(0);
      const saved = (await session.invoke('get_all_settings')).custom_providers.find(item => item.name === 'One model');
      expect(saved).toMatchObject({
        supports_transcription: !!speech, transcription_models: speech ? [speech] : [],
        supports_cleanup: !!cleanup, cleanup_models: cleanup ? [cleanup] : [],
      });
    });
  }

  test('a server of your own asks for a model when both kinds are empty', async ({ page, session }) => {
    const dialog = await openOwn(page);
    await dialog.getByLabel('Name', { exact: true }).fill('No model');
    await dialog.getByLabel('Address').fill('http://localhost:9/v1');
    await dialog.getByRole('button', { name: 'Add provider' }).click();
    await expect(dialog.getByText('Add at least one model.')).toHaveCount(1);
    await expect(dialog.getByLabel('Speech model')).toBeFocused();
    expect((await session.invoke('get_all_settings')).custom_providers ?? []).toHaveLength(before.length);
  });

  test('editing a provider down to one kind moves the other kind to its backup', async ({ page, session }) => {
    const keys = ['transcription_default_model', 'transcription_fallback_models', 'cleanup_default_model', 'cleanup_fallback_models', 'model_picker'];
    const chosen = await session.invoke('get_all_settings');
    const id = 'custom:12345678-1234-1234-8234-123456789013';
    const save = (key, value) => session.invoke('save_setting', { key, value });
    try {
      await save('custom_providers', [{
        id, name: 'Two kinds', protocol: 'openai', base_url: 'http://localhost:9/v1', requires_key: false, supports_transcription: true, supports_cleanup: true,
        auth_header: null, extra_headers: {}, body_overrides: null, transcription_models: ['test-speech'], cleanup_models: ['test-chat'],
      }]);
      await save('transcription_default_model', `${id}/test-speech`);
      await save('transcription_fallback_models', []);
      await save('cleanup_default_model', `${id}/test-chat`);
      await save('cleanup_fallback_models', ['groq/qwen/qwen3.8-27b']);
      await page.reload();
      await openModels(page);
      await page.locator(`[data-row="${id}"] .hit`).click();
      await page.getByRole('dialog', { name: 'Two kinds', exact: true }).getByRole('button', { name: 'Edit', exact: true }).click();
      await expect(page.getByRole('dialog')).toHaveCount(1);
      const dialog = page.getByRole('dialog');
      await dialog.getByRole('button', { name: 'Remove test-chat' }).click();
      await dialog.getByRole('button', { name: 'Save', exact: true }).click();
      await expect(dialog).toHaveCount(0);
      const saved = await session.invoke('get_all_settings');
      expect(saved.custom_providers.find(item => item.id === id)).toMatchObject({ supports_transcription: true, supports_cleanup: false, cleanup_models: [] });
      expect(saved).toMatchObject({
        transcription_default_model: `${id}/test-speech`,
        cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_fallback_models: [],
      });
      // Opening the page again must not count the backup as picked by hand.
      await expect.poll(async () => (await session.invoke('get_all_settings')).model_picker?.picked).not.toContain('cleanup');
    } finally {
      for (const key of keys) await save(key, chosen[key] ?? (key === 'model_picker' ? null : key.endsWith('_models') ? [] : key.startsWith('cleanup') ? 'groq/qwen/qwen3.8-27b' : 'groq/whisper-large-v3-turbo'));
    }
  });

  test('Cohere needs only a key', async ({ page, session }) => {
    await answerKeys(page, { status: 'valid', message: '' });
    const dialog = await openPicker(page);
    await dialog.getByRole('button', { name: 'Cohere', exact: true }).click();
    await expect(dialog.getByText('Speech only. Your recordings go to api.cohere.com.')).toBeVisible();
    await dialog.getByLabel('API key', { exact: true }).fill('synthetic-key');
    await dialog.getByRole('button', { name: 'Connect Cohere' }).click();
    await expect(page.getByRole('status').filter({ hasText: 'Cohere added.' })).toBeVisible();
    const saved = (await session.invoke('get_all_settings')).custom_providers.find(item => item.name === 'Cohere');
    expect(saved).toMatchObject({ protocol: 'openai', base_url: 'https://api.cohere.com/v2', requires_key: true, supports_transcription: true, supports_cleanup: false, transcription_models: ['cohere-transcribe-2.0'] });
  });

  test('the first field does not take focus from one already in use', async ({ page }) => {
    const dialog = await openPicker(page);
    // Everything in one go, so the click lands before the frame in which the first field asks for focus.
    await page.evaluate(async () => {
      [...document.querySelectorAll('[role="dialog"] button')].find(button => button.textContent.trim() === 'Cloudflare').click();
      while (!document.getElementById('add-service-form-key')) await Promise.resolve();
      document.getElementById('add-service-form-key').focus();
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    });
    await expect(dialog.getByLabel('API key', { exact: true })).toBeFocused();
  });

  test('Escape closes an open menu before the dialog', async ({ page }) => {
    const dialog = await openOwn(page);
    await dialog.getByRole('button', { name: 'More options' }).click();
    const format = dialog.getByRole('button', { name: /Format/ }).or(dialog.getByRole('combobox', { name: /Format/ }));
    await format.click();
    await expect(format).toHaveAttribute('aria-expanded', 'true');
    await page.keyboard.press('Escape');
    await expect(format).toHaveAttribute('aria-expanded', 'false');
    await expect(dialog).toHaveCount(1);
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
  });

  test('fits a phone', async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 640 });
    const dialog = await openPicker(page);
    expect(await overflows(page)).toBe(false);
    await dialog.getByRole('button', { name: 'My own server' }).click();
    await expect(dialog.getByRole('button', { name: 'Add provider' })).toBeInViewport();
    expect(await overflows(page)).toBe(false);
  });
});
