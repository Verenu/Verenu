import { test, expect } from './fixtures.mjs';

const BUILTIN = { groq: 'Groq', openai: 'OpenAI', google: 'Gemini', assemblyai: 'AssemblyAI', openrouter: 'OpenRouter', xai: 'xAI' };

test('Models & providers lists every service with its price, privacy and one next step', async ({ page, session, cachedCatalogs }, testInfo) => {
  const status = await session.invoke('get_api_key_status');
  const unsaved = Object.keys(BUILTIN).filter(id => status[id] !== true);

  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.models"]').click();
  await expect(page.getByRole('heading', { name: 'Models & providers', exact: true })).toBeVisible();
  const more = page.getByRole('button', { name: /^Show \d+ more$/ });
  if (await more.count()) await more.click();
  for (const id of Object.keys(BUILTIN)) {
    const row = page.locator(`[data-setting-target="api-key-${id}"]`);
    await expect(row).toContainText(/Free to start|free credit|an hour|per model/);
    await expect(row.getByRole('button', { name: /Goes to / })).toBeVisible();
  }

  if (unsaved.length) {
    const id = unsaved[unsaved.length - 1];
    const row = page.locator(`[data-setting-target="api-key-${id}"]`);
    await row.locator('.hit').click();
    const form = row.getByRole('form', { name: 'Provider key form' });
    await expect(form.getByRole('button', { name: /^Open / })).toBeVisible();
    await expect(form).toContainText('An API key is');
    const connect = form.getByRole('button', { name: new RegExp(`^Connect (and use )?${BUILTIN[id]}$`) });
    await expect(connect).toBeDisabled();
    await form.getByLabel(`${BUILTIN[id]} API key`, { exact: true }).fill('synthetic-draft');
    await expect(connect).toBeEnabled();
    await expect(form.locator('.key-input')).toHaveAttribute('type', 'password');
    await form.getByRole('button', { name: 'Show the key' }).click();
    await expect(form.locator('.key-input')).toHaveAttribute('type', 'text');
    await form.getByRole('button', { name: 'Hide the key' }).click();
    await page.screenshot({ path: testInfo.outputPath('service-connect.png') });
    await row.locator('.hit').click();
    await expect(form).toHaveCount(0);
  }
  expect(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)).toBe(false);
});

test('Add another service offers presets and your own address', async ({ page }) => {
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.models"]').click();
  await page.getByRole('button', { name: /^Add another service/ }).click();
  const picker = page.getByRole('group', { name: 'Choose a provider' });
  await expect(picker).toBeVisible();
  await expect(picker.getByRole('button', { name: /Ollama/ })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog')).toHaveCount(0);
});
