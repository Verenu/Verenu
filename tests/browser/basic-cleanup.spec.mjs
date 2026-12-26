import { test, expect } from './fixtures.mjs';
import path from 'node:path';

test('a context group offers no Basic cleanup, and voice commands stay in Settings Text', async ({ page, session }) => {
  const context = await session.invoke('create_context', { name: `Voice hint ${Date.now()}`, contextualFormattingDisabled: false });
  try {
    await page.reload();
    await page.locator(`[data-debug-id="context.${context.id}"]`).click();
    await page.getByRole('button', { name: 'Cleanup', exact: true }).click();
    const choices = page.getByRole('listbox', { name: 'Cleanup', exact: true });
    await expect(choices.getByRole('option', { name: /^Light/ })).toBeVisible();
    await expect(choices.getByRole('option', { name: /^Basic/ })).toHaveCount(0);
    await page.keyboard.press('Escape');
    await page.locator('[data-debug-id="nav.settings"]').click();
    await page.locator('[data-debug-id="settings.text"]').click();
    await expect(page.getByRole('switch', { name: 'Voice commands', exact: true })).toBeVisible();
  } finally { await session.invoke('delete_context', { contextId: context.id }); }
});

test('Previous Basic remains active until a replacement is selected; voice commands persist independently', async ({ page, session }, testInfo) => {
  const previous = await session.invoke('get_all_settings');
  const previousIntensity = await session.invoke('get_setting', { key: 'cleanup_intensity' });
  try {
    await session.invoke('save_setting', { key: 'cleanup_enabled', value: true });
    await session.invoke('save_setting', { key: 'cleanup_intensity', value: 'rules' });
    await session.invoke('save_setting', { key: 'voice_commands_enabled', value: false });
    await page.reload();
    await page.locator('[data-debug-id="nav.style"]').click();
    await expect(page.getByRole('switch', { name: 'Voice commands', exact: true })).toHaveCount(0);
    await page.locator('[data-debug-id="nav.settings"]').click();
    await page.locator('[data-debug-id="settings.text"]').click();
    const commands = page.getByRole('switch', { name: 'Voice commands', exact: true });
    await expect(commands).toHaveAttribute('aria-checked', 'false');
    await commands.click();
    await expect(commands).toHaveAttribute('aria-checked', 'true');
    expect(await session.invoke('get_setting', { key: 'voice_commands_enabled' })).toBe(true);
    await page.reload();
    await page.locator('[data-debug-id="nav.style"]').click();
    const basic = page.getByRole('button', { name: /^Basic / });
    await expect(basic).toHaveCount(0);
    for (const level of ['Off', 'Light', 'Medium', 'Strong']) {
      await expect(page.getByRole('button', { name: new RegExp(`^${level} `) })).toBeVisible();
    }
    await expect(page.getByRole('button', { name: 'Edit Basic cleanup prompt' })).toHaveCount(0);
    await expect(page.getByText('Your previous Basic cleanup setting is still active', { exact: false })).toBeVisible();
    await page.reload();
    await page.locator('[data-debug-id="nav.settings"]').click();
    await page.locator('[data-debug-id="settings.text"]').click();
    await expect(commands).toHaveAttribute('aria-checked', 'true');
    await page.reload();
    await page.locator('[data-debug-id="nav.style"]').click();
    expect(await session.invoke('get_setting', { key: 'cleanup_intensity' })).toBe('rules');
    await page.getByRole('button', { name: /^Light / }).click();
    await expect.poll(() => session.invoke('get_setting', { key: 'cleanup_intensity' })).toBe('light');
    await expect(page.getByText('Your previous Basic cleanup setting is still active', { exact: false })).toHaveCount(0);
    await page.locator('[data-debug-id="nav.settings"]').click();
    await page.locator('[data-debug-id="settings.text"]').click();
    await commands.scrollIntoViewIfNeeded();
    await page.screenshot({ path: path.join(path.dirname(process.env.VERENU_SESSION_ACCESS_FILE), `basic-cleanup-${testInfo.project.name}.png`) });
  } finally {
    await session.invoke('save_setting', { key: 'cleanup_intensity', value: previousIntensity ?? 'medium' });
    await session.invoke('save_setting', { key: 'voice_commands_enabled', value: previous.voice_commands_enabled ?? false });
    await session.invoke('save_setting', { key: 'cleanup_enabled', value: previous.cleanup_enabled ?? true });
  }
});

test('Context cleanup note follows the effective cleanup when a group inherits it', async ({ page, session }) => {
  const previousIntensity = await session.invoke('get_setting', { key: 'cleanup_intensity' });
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
    await session.invoke('save_setting', { key: 'cleanup_intensity', value: 'rules' });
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

    await session.invoke('save_setting', { key: 'cleanup_intensity', value: 'medium' });
    await open('Medium');
    await expect(note).toHaveCount(0);
    await cleanup.click();
    await expect(choices.getByRole('option', { name: /^Light/ })).toBeVisible();
    await expect(choices.getByRole('option', { name: /^Basic/ })).toHaveCount(0);
  } finally {
    await session.invoke('delete_context', { contextId: context.id });
    await session.invoke('save_setting', { key: 'cleanup_intensity', value: previousIntensity ?? 'medium' });
    await page.reload();
  }
});

for (const reducedMotion of ['no-preference', 'reduce']) {
  test(`Voice commands details animate open and closed (${reducedMotion})`, async ({ page, session }) => {
    const previous = await session.invoke('get_all_settings');
    try {
      await page.emulateMedia({ reducedMotion });
      await page.reload();
      await page.locator('[data-debug-id="nav.settings"]').click();
      await page.locator('[data-debug-id="settings.text"]').click();
      const more = page.getByRole('button', { name: 'What you can say' });
      const details = page.locator('#voice-commands-details');
      await expect(more).toHaveAttribute('aria-expanded', 'false');
      await expect(more).not.toHaveAttribute('aria-controls', /.+/);
      await expect(details).toHaveCount(0);
      await page.evaluate(() => {
        window.__voiceAnimations = [];
        const animate = Element.prototype.animate;
        Element.prototype.animate = function (...args) {
          if (this.id === 'voice-commands-details') window.__voiceAnimations.push(args[1]?.duration ?? args[1]);
          return animate.apply(this, args);
        };
      });
      const durations = () => page.evaluate(() => window.__voiceAnimations);
      await more.click();
      await expect(more).toHaveAttribute('aria-expanded', 'true');
      await expect(more).toHaveAttribute('aria-controls', 'voice-commands-details');
      await expect.poll(durations).toContain(reducedMotion === 'reduce' ? 120 : 200);
      await expect(details).toBeVisible();
      await expect(details).toContainText('scratch that');
      await expect(details).toContainText('never edit text already in another app');
      const chevron = more.locator('svg');
      await expect(chevron).toHaveClass(/open/);
      await expect.poll(() => chevron.evaluate((el) => getComputedStyle(el).transform)).not.toBe('none');
      await more.press('Enter');
      await expect(more).toHaveAttribute('aria-expanded', 'false');
      await expect(details).toHaveCount(0);
    } finally {
      await page.emulateMedia({ reducedMotion: null });
      await session.invoke('save_setting', { key: 'voice_commands_enabled', value: previous.voice_commands_enabled ?? false });
    }
  });
}
