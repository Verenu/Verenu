import { test, expect, holdCommand, agentChanged, emit, answerTo, openSettings } from './fixtures.mjs';

test('an accent choice cannot overwrite a concurrent agent change', async ({ page, session }) => {
  const held = await holdCommand(page, 'save_model_settings_if_unchanged');
  await page.evaluate(async () => {
    const actions = await import('/src/lib/appearanceActions.ts');
    window.__accentResult = actions.persistAccentColor('#D2637A');
  });
  await held.sent;
  await session.save({ accent_color: '#4F7FD8' });
  await agentChanged(page, 'accent_color');
  held.release();
  expect(await page.evaluate(() => window.__accentResult)).toBe(false);
  expect(await session.setting('accent_color')).toBe('#4F7FD8');
  await expect.poll(() => page.evaluate(async () => (await import('/src/lib/stores.svelte.ts')).appStore.accentColor)).toBe('#4F7FD8');
});

test('applying a palette preserves a concurrent agent appearance change', async ({ page, session }) => {
  const agentTheme = { background: '#202020', foreground: '#EEEEEE', sidebar: null, surface: null };
  const held = await holdCommand(page, 'save_model_settings_if_unchanged');
  await page.evaluate(async () => {
    const actions = await import('/src/lib/appearanceActions.ts');
    window.__paletteResult = actions.applyPalette({ background: '#FFFFFF', foreground: '#111111', sidebar: null, surface: null });
  });
  await held.sent;
  await session.save({ custom_theme: agentTheme });
  await agentChanged(page, 'custom_theme');
  held.release();
  expect(await page.evaluate(() => window.__paletteResult)).toBe(false);
  expect(await session.setting('custom_theme')).toEqual(agentTheme);
});

test('agent appearance and legacy changes update the running app', async ({ page, session }) => {
  const keys = ['appearance_mode', 'accent_color', 'legacy_features_enabled'];
  await page.evaluate(async () => {
    window.__agentAccentEvents = [];
    await (await import('/src/lib/tauri.ts')).listen('verenu:accent-color-changed', event => window.__agentAccentEvents.push(event.payload));
  });
  await session.save({ appearance_mode: 'dark', accent_color: '#D2637A', legacy_features_enabled: true });
  await agentChanged(page, ...keys);
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await expect.poll(() => page.evaluate(async () => {
    const { appStore } = await import('/src/lib/stores.svelte.ts');
    return [appStore.accentColor, appStore.legacyFeaturesEnabled];
  })).toEqual(['#D2637A', true]);
  await expect.poll(() => page.evaluate(() => window.__agentAccentEvents)).toContain('#D2637A');
});

test('a theme save rejects an agent update made before its commit', async ({ page, session }) => {
  const agentTheme = { id: 'test-agent-theme', name: 'Agent theme', accent: null, palette: { background: '#101010', foreground: '#FFFFFF', sidebar: null, surface: null } };
  const held = await holdCommand(page, 'save_model_settings_if_unchanged');
  await page.evaluate(async () => {
    const editor = await import('/src/lib/themeEditor.svelte.ts');
    editor.openThemeEditor({ seed: { background: '#FFFFFF', foreground: '#101010', sidebar: null, surface: null }, name: 'User theme' });
    void editor.saveThemeEditor();
  });
  await held.sent;
  await session.save({ custom_themes: [agentTheme] });
  await agentChanged(page, 'custom_themes');
  held.release();
  await expect.poll(() => page.evaluate(async () => (await import('/src/lib/themeEditor.svelte.ts')).themeEditor.error)).not.toBe('');
  expect(await session.setting('custom_themes')).toEqual([agentTheme]);
});

test('a late appearance response cannot replace a newer agent change', async ({ page, session }) => {
  await session.save({ appearance_mode: 'light' });
  const held = await holdCommand(page, 'get_setting', 'appearance_mode', { answered: true, once: true });
  await agentChanged(page, 'appearance_mode');
  await held.sent;
  await session.save({ appearance_mode: 'dark' });
  await agentChanged(page, 'appearance_mode');
  await expect.poll(() => page.evaluate(async () => (await import('/src/lib/stores.svelte.ts')).appStore.appearanceMode)).toBe('dark');
  const completed = answerTo(page, 'get_setting', 'appearance_mode');
  held.release();
  await completed;
  await expect.poll(() => page.evaluate(async () => (await import('/src/lib/stores.svelte.ts')).appStore.appearanceMode)).toBe('dark');
});

test('a pending cleanup toggle reconciles after an agent change', async ({ page, session }) => {
  await session.save({ cleanup_enabled: true });
  await page.reload();
  await openSettings(page, 'text');
  const toggle = page.locator('[data-setting-target="text-cleanup"] [role="switch"]');
  await expect(toggle).toHaveAttribute('aria-checked', 'true');
  const held = await holdCommand(page, 'save_setting_if_unchanged', 'cleanup_enabled');
  await toggle.click();
  await page.getByRole('button', { name: 'Turn off' }).click();
  await held.sent;
  await session.save({ cleanup_enabled: true });
  await agentChanged(page, 'cleanup_enabled');
  await expect(toggle).toHaveAttribute('aria-checked', 'true');
  held.release();
  await expect.poll(() => session.setting('cleanup_enabled')).toBe(false);
  await expect(toggle).toHaveAttribute('aria-checked', 'false');
});

test('the pill keeps a newer appearance event while its startup read is delayed', async ({ page, session }) => {
  await session.save({ appearance_mode: 'light' });
  const held = await holdCommand(page, 'get_setting', 'appearance_mode', { answered: true });
  await page.goto(new URL('/pill.html', session.access.localAccessUrl).toString());
  await held.sent;
  await session.save({ appearance_mode: 'dark' });
  await emit(page, 'verenu:appearance-mode-changed', 'dark');
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  const response = page.waitForResponse(result => result.request().postDataJSON()?.args?.key === 'appearance_mode');
  held.release();
  await response;
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
});

test('a late interface font read cannot replace a newer font choice', async ({ page, session }) => {
  await session.save({ interface_font: 'default' });
  const held = await holdCommand(page, 'get_setting', 'interface_font', { answered: true, once: true });
  await agentChanged(page, 'interface_font');
  await held.sent;
  await openSettings(page, 'appearance');
  await page.getByRole('radio', { name: 'Mono', exact: true }).click();
  await expect.poll(() => session.setting('interface_font')).toBe('mono');
  const completed = answerTo(page, 'get_setting', 'interface_font');
  held.release();
  await completed;
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  await expect(page.locator('html')).toHaveAttribute('data-font', 'mono');
  await expect(page.getByRole('radio', { name: 'Mono', exact: true })).toHaveAttribute('aria-checked', 'true');
});

test('a font refresh during a pending font save cannot undo the choice', async ({ page, session }) => {
  await session.save({ interface_font: 'default' });
  const held = await holdCommand(page, 'save_setting', 'interface_font');
  await openSettings(page, 'appearance');
  await page.getByRole('radio', { name: 'Mono', exact: true }).click();
  await held.sent;
  const refreshed = answerTo(page, 'get_setting', 'interface_font');
  await agentChanged(page, 'interface_font');
  await refreshed;
  held.release();
  await expect.poll(() => session.setting('interface_font')).toBe('mono');
  await expect(page.locator('html')).toHaveAttribute('data-font', 'mono');
  await expect(page.getByRole('radio', { name: 'Mono', exact: true })).toHaveAttribute('aria-checked', 'true');
});

test('an agent font change right after a font save commits is kept', async ({ page, session }) => {
  await session.save({ interface_font: 'default' });
  const held = await holdCommand(page, 'save_setting', 'interface_font', { answered: true });
  await openSettings(page, 'appearance');
  await page.getByRole('radio', { name: 'Mono', exact: true }).click();
  await held.sent;
  await session.save({ interface_font: 'system' });
  const refreshed = answerTo(page, 'get_setting', 'interface_font');
  await agentChanged(page, 'interface_font');
  await refreshed;
  held.release();
  await expect(page.getByRole('radio', { name: 'System font', exact: true })).toHaveAttribute('aria-checked', 'true');
  await expect(page.locator('html')).toHaveAttribute('data-font', 'system');
});

test('a failed font save keeps an agent font change that landed meanwhile', async ({ page, session }) => {
  await session.save({ interface_font: 'default' });
  const held = await holdCommand(page, 'save_setting', 'interface_font', { reply: { status: 500, contentType: 'application/json', body: JSON.stringify({ error: 'synthetic save failure' }) } });
  await openSettings(page, 'appearance');
  await page.getByRole('radio', { name: 'Mono', exact: true }).click();
  await held.sent;
  await session.save({ interface_font: 'system' });
  const refreshed = answerTo(page, 'get_setting', 'interface_font');
  await agentChanged(page, 'interface_font');
  await refreshed;
  held.release();
  await expect(page.getByRole('alert').filter({ hasText: 'Could not save the font' })).toBeVisible();
  await expect(page.getByRole('radio', { name: 'System font', exact: true })).toHaveAttribute('aria-checked', 'true');
  await expect(page.locator('html')).toHaveAttribute('data-font', 'system');
});
