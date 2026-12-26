import { test, expect } from './fixtures.mjs';
import path from 'node:path';
const evidenceDir = path.dirname(process.env.VERENU_SESSION_ACCESS_FILE);

test('desktop Context paste preference saves and survives reload and duplication', async ({ page, session }) => {
  await page.getByRole('button', { name: 'New context group', exact: true }).click();
  await page.locator('#context-name').fill('Synthetic CLI context');
  await page.getByRole('button', { name: 'Create context group', exact: true }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  let context = (await session.invoke('get_contexts')).find(row => row.name === 'Synthetic CLI context');
  let duplicate;
  const more = page.getByRole('button', { name: 'More options', exact: true });
  const toggle = page.getByRole('switch', { name: 'Paste in chunks', exact: true });
  try {
    await expect(toggle).toHaveCount(0);
    await more.click();
    await expect(toggle).toHaveAttribute('aria-checked', 'false');
    await toggle.click();
    await expect.poll(async () => (await session.invoke('get_contexts')).find(row => row.id === context.id).paste_in_chunks).toBe(true);
    await page.reload();
    await page.locator(`[data-debug-id="context.${context.id}"]`).click();
    await more.click();
    await expect(toggle).toHaveAttribute('aria-checked', 'true');
    await toggle.scrollIntoViewIfNeeded();
    await page.screenshot({ path: path.join(evidenceDir, `paste-chunks-desktop-${test.info().project.name}.png`) });
    duplicate = await session.invoke('duplicate_context', { contextId: context.id });
    expect(duplicate.paste_in_chunks).toBe(true);
    await session.invoke('update_context_settings', { contextId: context.id, contextualFormattingDisabled: false });
    context = (await session.invoke('get_contexts')).find(row => row.id === context.id);
    expect(context.paste_in_chunks).toBe(true);
    await session.invoke('update_context_settings', { contextId: context.id, contextualFormattingDisabled: false, pasteInChunks: false });
    expect((await session.invoke('get_contexts')).find(row => row.id === context.id).paste_in_chunks).toBe(false);
  } finally {
    if (duplicate) await session.invoke('delete_context', { contextId: duplicate.id });
    if (context) await session.invoke('delete_context', { contextId: context.id });
  }
});

test('mobile Context editor hides desktop paste preference and preserves synced value', async ({ browser, session }) => {
  const mobile = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true, userAgent: 'Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 Chrome/131.0.0.0 Mobile Safari/537.36' });
  const page = await mobile.newPage();
  const context = await session.invoke('create_context', { name: 'Synced desktop CLI', contextualFormattingDisabled: false, pasteInChunks: true });
  try {
    await page.goto(session.access.localAccessUrl);
    await page.getByRole('button', { name: 'Groups', exact: true }).click();
    await page.getByRole('tab', { name: 'Synced desktop CLI', exact: true }).click();
    await page.getByRole('button', { name: 'More options', exact: true }).click();
    await page.getByRole('button', { name: 'Smart spacing and capitalization', exact: true }).scrollIntoViewIfNeeded();
    await expect(page.getByRole('switch', { name: 'Paste in chunks', exact: true })).toHaveCount(0);
    await page.screenshot({ path: path.join(evidenceDir, `paste-chunks-mobile-${test.info().project.name}.png`) });
    await page.getByRole('button', { name: 'Edit context group', exact: true }).click();
    await page.locator('#context-name').fill('Synced desktop tool');
    await page.getByRole('button', { name: 'Save changes', exact: true }).click();
    await expect(page.getByRole('dialog')).toHaveCount(0);
    expect((await session.invoke('get_contexts')).find(row => row.id === context.id).name).toBe('Synced desktop tool');
    expect((await session.invoke('get_contexts')).find(row => row.id === context.id).paste_in_chunks).toBe(true);
  } finally {
    await mobile.close();
    await session.invoke('delete_context', { contextId: context.id });
  }
});
