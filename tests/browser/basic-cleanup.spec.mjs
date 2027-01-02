import { test, expect, openStyle, openSettings } from './fixtures.mjs';
import path from 'node:path';

test('Previous Basic remains active until a replacement is selected; voice commands persist independently', async ({ page, session }, testInfo) => {
  await session.save({ cleanup_enabled: true, cleanup_intensity: 'rules', voice_commands_enabled: false });
  await page.reload();
  await openStyle(page);
  await expect(page.getByRole('switch', { name: 'Voice commands', exact: true })).toHaveCount(0);
  await page.locator('[data-debug-id="settings.text"]').click();
  const commands = page.getByRole('switch', { name: 'Voice commands', exact: true });
  await expect(commands).toHaveAttribute('aria-checked', 'false');
  await commands.click();
  await expect(commands).toHaveAttribute('aria-checked', 'true');
  expect(await session.setting('voice_commands_enabled')).toBe(true);
  await page.reload();
  await openStyle(page);
  const basic = page.getByRole('button', { name: /^Basic / });
  await expect(basic).toHaveCount(0);
  for (const level of ['Off', 'Light', 'Medium', 'Strong']) {
    await expect(page.getByRole('button', { name: new RegExp(`^${level} `) })).toBeVisible();
  }
  await expect(page.getByRole('button', { name: 'Edit Basic cleanup prompt' })).toHaveCount(0);
  await expect(page.getByText('Your previous Basic cleanup setting is still active', { exact: false })).toBeVisible();
  await page.reload();
  await openSettings(page, 'text');
  await expect(commands).toHaveAttribute('aria-checked', 'true');
  await page.reload();
  await openStyle(page);
  expect(await session.setting('cleanup_intensity')).toBe('rules');
  await page.getByRole('button', { name: /^Light / }).click();
  await expect.poll(() => session.setting('cleanup_intensity')).toBe('light');
  await expect(page.getByText('Your previous Basic cleanup setting is still active', { exact: false })).toHaveCount(0);
  await page.locator('[data-debug-id="settings.text"]').click();
  await commands.scrollIntoViewIfNeeded();
  await page.screenshot({ path: path.join(path.dirname(process.env.VERENU_SESSION_ACCESS_FILE), `basic-cleanup-${testInfo.project.name}.png`) });
});

test('Context cleanup note follows the effective cleanup when a group inherits it', async ({ page, session }) => {
  const context = await session.invoke('create_context', { name: `Inherited hint ${Date.now()}`, contextualFormattingDisabled: false });
  const cleanup = page.getByRole('button', { name: 'Cleanup', exact: true });
  const choices = page.getByRole('listbox', { name: 'Cleanup', exact: true });
  const note = page.getByRole('note');
  const saved = async () => (await session.invoke('get_contexts')).find((item) => item.id === context.id).cleanup_intensity ?? null;
  const open = async (inherited) => {
    await page.reload();
    await page.locator(`[data-debug-id="context.${context.id}"]`).click();
    await expect(cleanup).toContainText(`${inherited} (default)`);
  };
  try {
    await session.save({ cleanup_intensity: 'rules' });
    await open('Basic');
    await expect(note).toContainText('Basic is an older level that ignores tone and instructions.');
    await cleanup.click();
    await choices.getByRole('option', { name: /^Light/ }).click();
    await expect.poll(saved).toBe('light');
    await expect(note).toHaveCount(0);
    await cleanup.click();
    await choices.getByRole('option', { name: /^Default/ }).click();
    await expect.poll(saved).toBeNull();
    await expect(note).toContainText('Basic is an older level');

    await session.save({ cleanup_intensity: 'medium' });
    await open('Medium');
    await expect(note).toHaveCount(0);
    await cleanup.click();
    await expect(choices.getByRole('option', { name: /^Light/ })).toBeVisible();
    await expect(choices.getByRole('option', { name: /^Basic/ })).toHaveCount(0);
  } finally {
    await session.invoke('delete_context', { contextId: context.id });
    await page.reload();
  }
});
