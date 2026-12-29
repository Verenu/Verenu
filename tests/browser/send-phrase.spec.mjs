import { androidPhone, test, expect } from './fixtures.mjs';

const openText = async (page) => {
  await page.reload();
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.text"]').click();
};

test('The send phrase is off by default, refuses an empty phrase, and warns about a common word', async ({ page, session }, testInfo) => {
  const previous = await session.invoke('get_all_settings');
  const saved = (key) => session.invoke('get_setting', { key });
  try {
    await openText(page);
    const toggle = page.getByRole('switch', { name: 'Press Enter when I say the send phrase', exact: true });
    const field = page.getByRole('textbox', { name: 'Send phrase', exact: true });
    await expect(toggle).toHaveAttribute('aria-checked', 'false');
    await expect(field).toHaveValue('okay, send it');
    await field.scrollIntoViewIfNeeded();
    await page.screenshot({ path: testInfo.outputPath('send-phrase.png'), animations: 'disabled' });

    await toggle.click();
    await expect.poll(() => saved('send_phrase_enabled')).toBe(true);

    await field.fill('   ');
    await field.blur();
    await expect(page.getByRole('alert')).toContainText('Enter a phrase.');
    await page.screenshot({ path: testInfo.outputPath('send-phrase-empty.png'), animations: 'disabled' });
    expect(await saved('send_phrase')).not.toBe('');
    await expect(session.invoke('save_setting', { key: 'send_phrase', value: ' ' })).rejects.toThrow();

    await field.fill('Send');
    await field.press('Enter');
    await expect(page.getByText('This is a common word.', { exact: false })).toBeVisible();
    await expect.poll(() => saved('send_phrase')).toBe('Send');
    await page.screenshot({ path: testInfo.outputPath('send-phrase-common.png'), animations: 'disabled' });

    await field.fill('  ship   it ');
    await field.blur();
    await expect.poll(() => saved('send_phrase')).toBe('ship it');
    await expect(field).toHaveValue('ship it');
    await expect(page.getByText('This is a common word.', { exact: false })).toHaveCount(0);
    await openText(page);
    await expect(field).toHaveValue('ship it');
    await expect(toggle).toHaveAttribute('aria-checked', 'true');
  } finally {
    await session.invoke('save_setting', { key: 'send_phrase', value: previous.send_phrase ?? 'okay, send it' });
    await session.invoke('save_setting', { key: 'send_phrase_enabled', value: previous.send_phrase_enabled ?? false });
  }
});

test('A phrase changed while the last one is still being saved is saved too', async ({ page, session }) => {
  const previous = await session.invoke('get_all_settings');
  const saved = () => session.invoke('get_setting', { key: 'send_phrase' });
  try {
    await openText(page);
    const field = page.getByRole('textbox', { name: 'Send phrase', exact: true });
    await expect(field).toHaveValue('okay, send it');
    // Verenu has stored the phrase, but the page does not know yet.
    let answer;
    const held = new Promise((resolve) => { answer = resolve; });
    await page.route('**/__verenu_dev/invoke', async (route) => {
      const { command, args } = route.request().postDataJSON() ?? {};
      if (command !== 'save_setting_if_unchanged' || args.value !== 'Send') return route.fallback();
      const response = await route.fetch();
      await held;
      await route.fulfill({ response });
    });
    await field.fill('Send');
    await field.press('Enter');
    await expect.poll(saved).toBe('Send');
    await field.fill('ship it');
    await field.blur();
    answer();
    await expect.poll(saved).toBe('ship it');
    await expect(field).toHaveValue('ship it');
    await expect(page.getByRole('alert')).toHaveCount(0);
  } finally { await session.invoke('save_setting', { key: 'send_phrase', value: previous.send_phrase ?? 'okay, send it' }); }
});

test('A group can turn the send phrase on or off for itself', async ({ page, session }, testInfo) => {
  const group = await session.invoke('create_context', { name: `Chat apps ${Date.now()}`, contextualFormattingOverride: null });
  const saved = async () => (await session.invoke('get_contexts')).find((context) => context.id === group.id).send_phrase_override ?? null;
  try {
    await page.reload();
    await page.locator(`[data-debug-id="context.${group.id}"]`).click();
    await page.getByRole('button', { name: 'More options', exact: true }).click();
    const choice = page.locator('[data-part="send"]').getByRole('button');
    await expect(choice).toContainText('Off (default)');
    await choice.scrollIntoViewIfNeeded();
    await choice.click();
    await page.getByRole('option', { name: 'On', exact: true }).click();
    await expect.poll(saved).toBe(true);
    await expect(choice).toHaveText('On');
    await expect(choice.getByText('On', { exact: true })).toHaveCSS('opacity', '1');
    await page.waitForTimeout(400);
    await page.screenshot({ path: testInfo.outputPath('send-phrase-group.png'), animations: 'disabled' });
    await choice.click();
    await page.getByRole('option', { name: 'Off', exact: true }).click();
    await expect.poll(saved).toBe(false);
    await choice.click();
    await page.getByRole('option', { name: /^Default/ }).click();
    await expect.poll(saved).toBeNull();
  } finally { await session.invoke('delete_context', { contextId: group.id }); }
});

test.describe('on Android', () => {
  test.use(androidPhone);
  test('the send phrase is not offered', async ({ page }) => {
    await page.locator('.mobile-nav').getByRole('button', { name: 'Settings', exact: true }).click();
    await page.locator('.pane.active').getByRole('button', { name: /^Text/ }).click();
    await expect(page.getByRole('switch', { name: 'Voice commands', exact: true })).toBeVisible();
    await expect(page.locator('[data-setting-target="text-send-phrase"]')).toHaveCount(0);
  });
});
