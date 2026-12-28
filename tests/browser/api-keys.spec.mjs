import { test, expect, openModels } from './fixtures.mjs';

const BUILTIN = { groq: 'Groq', openai: 'OpenAI', google: 'Gemini', assemblyai: 'AssemblyAI', openrouter: 'OpenRouter', xai: 'xAI' };

test('Add provider lists every provider with what it costs, and hides a key until asked', async ({ page, session, cachedCatalogs }, testInfo) => {
  const status = await session.invoke('get_api_key_status');
  // The links to the providers are pressed here. They must not open a browser.
  const opened = [];
  await page.route('**/__verenu_dev/invoke', async route => {
    const { command, args } = route.request().postDataJSON();
    if (!/open/.test(command)) return route.fallback();
    opened.push(args);
    await route.fulfill({ status: 200, contentType: 'application/json', body: 'null' });
  });
  await page.addInitScript(() => { window.open = () => null; });
  await page.reload();
  await openModels(page);
  await expect(page.getByRole('heading', { name: 'Models & providers', exact: true })).toBeVisible();
  await page.locator('[data-row="add"]').click();
  const dialog = page.getByRole('dialog', { name: 'Add provider' });
  for (const [id, name] of Object.entries(BUILTIN)) {
    const line = dialog.getByRole('button', { name: new RegExp(`^${name}`) });
    await expect(line).toContainText(status[id] ? 'Connected' : /Free|credit|Paid/);
  }
  await expect(dialog).toContainText('An API key is');

  const [id, name] = Object.entries(BUILTIN).filter(([key]) => !status[key]).at(-1);
  await dialog.getByRole('button', { name: new RegExp(`^${name}`) }).click();
  const field = dialog.getByLabel(`${name} API key`, { exact: true });
  await expect(field, `${id} was chosen`).toBeFocused();
  await expect(dialog.getByRole('button', { name: 'Connect', exact: true })).toHaveCount(0);
  await field.pressSequentially('draft');
  await expect(dialog.getByRole('button', { name: 'Connect', exact: true })).toBeEnabled();
  await expect(field).toHaveAttribute('type', 'password');
  await dialog.getByRole('button', { name: 'Show the key' }).click();
  await expect(field).toHaveAttribute('type', 'text');
  await dialog.getByRole('button', { name: 'Hide the key' }).click();
  await expect(field).toHaveAttribute('type', 'password');
  await page.screenshot({ path: testInfo.outputPath('provider-connect.png') });
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(page.locator('[data-row="add"]')).toBeFocused();
  expect(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)).toBe(false);
});
