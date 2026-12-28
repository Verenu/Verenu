import { test, expect } from './fixtures.mjs';

const openPicker = async (page) => {
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.models"]').click();
  await page.locator('.models-body:not(.hydrating)').waitFor();
  await page.getByRole('button', { name: 'Add another service', exact: true }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('searchbox', { name: 'Search services' })).toBeFocused();
  return dialog;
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

test.describe('Add a service', () => {
  let before;
  test.beforeEach(async ({ session }) => { before = (await session.invoke('get_all_settings')).custom_providers ?? []; });
  test.afterEach(async ({ session }) => { await session.invoke('save_setting', { key: 'custom_providers', value: before }); });

  test('lists services by what they do, and search finds one', async ({ page }) => {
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

  test('adds a local app without a key and opens its row', async ({ page, session }) => {
    const dialog = await openPicker(page);
    await dialog.getByRole('button', { name: 'Ollama', exact: true }).click();
    await expect(dialog.getByLabel('Address')).toHaveValue('http://localhost:11434/v1');
    await expect(dialog.getByLabel('API key', { exact: true })).toHaveCount(0);
    await dialog.getByRole('button', { name: 'Add Ollama' }).click();
    await expect(dialog).toHaveCount(0);
    await expect(page.getByRole('status').filter({ hasText: 'Ollama added.' })).toBeVisible();
    const saved = (await session.invoke('get_all_settings')).custom_providers.find(item => item.name === 'Ollama');
    expect(saved).toMatchObject({ requires_key: false, supports_transcription: false, supports_cleanup: true, cleanup_models: ['llama3.2'] });
    await expect(page.locator(`[data-setting-target="api-key-${saved.id}"]`).getByRole('button', { name: 'Edit Ollama' })).toBeVisible();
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

  test('your own address points at the field that needs attention', async ({ page, session }) => {
    const dialog = await openPicker(page);
    await dialog.getByRole('button', { name: 'Use your own address' }).click();
    const add = dialog.getByRole('button', { name: 'Add service' });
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

    await page.getByRole('button', { name: 'Edit Test server' }).click();
    await expect(dialog.getByRole('heading', { name: 'Edit Test server' })).toBeVisible();
    await expect(dialog.getByRole('button', { name: 'Back to the list' })).toHaveCount(0);
    await dialog.getByLabel('Name', { exact: true }).fill('Renamed server');
    await dialog.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(page.getByRole('status').filter({ hasText: 'Renamed server saved.' })).toBeVisible();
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
    const dialog = await openPicker(page);
    await dialog.getByRole('button', { name: 'Use your own address' }).click();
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
    await dialog.getByRole('button', { name: 'Use your own address' }).click();
    await expect(dialog.getByRole('button', { name: 'Add service' })).toBeInViewport();
    expect(await overflows(page)).toBe(false);
  });
});
