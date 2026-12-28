import { test, expect } from './fixtures.mjs';

async function expectMenuInsideViewport(menu, page) {
  const bounds = await menu.boundingBox();
  const viewport = page.viewportSize();
  const content = await page.locator('.settings-page .panel:visible').last().boundingBox();
  expect(bounds).not.toBeNull();
  expect(content).not.toBeNull();
  const geometry = {
    menuId: await menu.getAttribute('id') ?? (await menu.getAttribute('aria-label') === 'Simulation provider' ? 'simulation-provider-menu' : null),
    bounds: { x: bounds.x, y: bounds.y, width: bounds.width, height: bounds.height },
    content: { x: content.x, y: content.y, width: content.width, height: content.height },
    viewport,
  };
  const diagnostic = (check) => `MENU_GEOMETRY:${JSON.stringify({ ...geometry, check })}`;
  expect(bounds.x, diagnostic('left-edge')).toBeGreaterThanOrEqual(0);
  expect(bounds.x + bounds.width, diagnostic('right-viewport')).toBeLessThanOrEqual(viewport.width);
  expect(bounds.y, diagnostic('top-panel')).toBeGreaterThanOrEqual(content.y);
  expect(bounds.y + bounds.height, diagnostic('bottom-panel')).toBeLessThanOrEqual(content.y + content.height);
  expect(bounds.x, diagnostic('left-panel')).toBeGreaterThanOrEqual(content.x);
  expect(bounds.x + bounds.width, diagnostic('right-panel')).toBeLessThanOrEqual(content.x + content.width);
}

async function expectMenuOptionsNotClipped(menu) {
  const hasClippedText = await menu.evaluate((element) =>
    [...element.querySelectorAll('.ui-dropdown-option')]
      .some((option) => option.scrollWidth > option.clientWidth + 1),
  );
  expect(hasClippedText).toBe(false);
}

async function waitForPanelMotion(target) {
  await expect(target).toBeVisible();
  await target.evaluate(async (element) => {
    const panel = element.closest('.panel-inner') ?? element;
    const animations = panel.getAnimations({ subtree: true });
    await Promise.all(animations.map((animation) => animation.finished.catch(() => {})));
  });
}

test('long spoken language menu keeps options readable and scrollable', async ({ page, session }) => {
  const originalLanguage = await session.invoke('get_setting', { key: 'transcription_language' });
  try {
    await page.locator('[data-debug-id="nav.settings"]').click();
    const trigger = page.getByRole('button', { name: 'Spoken language' });
    await waitForPanelMotion(trigger);
    await trigger.scrollIntoViewIfNeeded();
    await trigger.click();
    const menu = page.locator('#spoken-language-menu');
    await waitForPanelMotion(menu);
    const dimensions = await menu.evaluate(element => ({
      scrollable: element.scrollHeight > element.clientHeight,
      clippedRows: [...element.querySelectorAll('.ui-dropdown-option')]
        .filter(option => option.scrollHeight > option.clientHeight + 1).length,
    }));
    expect(dimensions.scrollable).toBe(true);
    expect(dimensions.clippedRows).toBe(0);
    const lastOption = menu.locator('.ui-dropdown-option').last();
    const label = await lastOption.locator('span').first().innerText();
    const code = await lastOption.locator('span').last().textContent();
    await lastOption.scrollIntoViewIfNeeded();
    await expect(lastOption).toBeInViewport();
    await lastOption.click();
    await expect(menu).toBeHidden();
    await expect(trigger).toContainText(label);
    await expect.poll(() => session.invoke('get_setting', { key: 'transcription_language' })).toBe(code);
  } finally {
    await session.invoke('save_setting', { key: 'transcription_language', value: originalLanguage ?? 'en' });
  }
});

test('privacy and model choice menus use compact styling and stay in the viewport', async ({ page, session }) => {
  const initialAdvanced = await session.invoke('get_setting', { key: 'advanced_model_ui' });
  await session.invoke('save_setting', { key: 'advanced_model_ui', value: true });
  // What is set for this computer only shows once there is a model on it.
  await page.route('**/__verenu_dev/invoke', async route => {
    if (route.request().postDataJSON()?.command !== 'list_local_stt_models') return route.fallback();
    const response = await route.fetch();
    await route.fulfill({ response, json: (await response.json()).map(model => ({ ...model, is_downloaded: model.id === 'parakeet-v3' })) });
  });

  try {
    await page.reload();
    await page.locator('[data-debug-id="nav.settings"]').click();

    await page.locator('[data-debug-id="settings.privacy"]:visible, button.settings-tab:visible').filter({ hasText: 'Privacy' }).click();
    const retention = page.getByRole('button', { name: 'Transcription history retention' });
    await waitForPanelMotion(retention);
    await expect(retention).toHaveClass(/ui-dropdown-trigger--compact/);
    await expect(retention).not.toHaveClass(/btn-ghost/);

    await retention.focus();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('option', { name: '30 days' })).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(page.getByRole('option', { name: '90 days' })).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(retention).toBeFocused();

    await retention.evaluate((element) => element.scrollIntoView({ block: 'center', inline: 'nearest' }));
    await waitForPanelMotion(retention);
    await retention.click();

    const retentionMenu = page.locator('#history-retention-menu');
    await expect(retentionMenu).toBeVisible();
    await expect(retentionMenu).toHaveClass(/ui-dropdown-menu--padded/);
    await waitForPanelMotion(retentionMenu);
    await expectMenuInsideViewport(retentionMenu, page);
    await page.keyboard.press('Escape');

    await page.locator('[data-debug-id="settings.models"]:visible, button.settings-tab:visible').filter({ hasText: 'Models' }).click();
    const memory = page.getByRole('button', { name: 'Free up memory' });
    await waitForPanelMotion(memory);
    await expect(memory).toHaveClass(/ui-dropdown-trigger--compact/);
    await expect(memory).not.toHaveClass(/btn-ghost/);
    const panelWidth = await memory.evaluate((element) => element.closest('.panel-inner').clientWidth);
    expect(await memory.evaluate((element) => parseFloat(getComputedStyle(element).minHeight))).toBe(panelWidth <= 440 ? 44 : 30);
    await memory.evaluate((element) => element.scrollIntoView({ block: 'center', inline: 'nearest' }));
    await waitForPanelMotion(memory);
    await memory.click();

    const memoryMenu = page.locator('#models-local-memory-policy-menu');
    await expect(memoryMenu).toBeVisible();
    await expect(memoryMenu).toHaveClass(/ui-dropdown-menu--padded/);
    await waitForPanelMotion(memoryMenu);
    await expectMenuInsideViewport(memoryMenu, page);
    const memoryOption = memoryMenu.locator('.ui-dropdown-option').first();
    const optionMetrics = await memoryOption.evaluate((element) => {
      const style = getComputedStyle(element);
      return {
        minHeight: style.minHeight,
        paddingTop: parseFloat(style.paddingTop),
        paddingBottom: parseFloat(style.paddingBottom),
      };
    });
    expect(optionMetrics.minHeight).toBe(panelWidth <= 440 ? '44px' : 'auto');
    expect(optionMetrics.paddingTop).toBe(panelWidth <= 440 ? 10 : 6);
    expect(optionMetrics.paddingBottom).toBe(panelWidth <= 440 ? 10 : 6);
    const menuWidth = await memoryMenu.evaluate((element) => element.getBoundingClientRect().width);
    expect(menuWidth).toBeGreaterThanOrEqual(196);
    await expectMenuOptionsNotClipped(memoryMenu);

    const about = page.locator('[data-debug-id="settings.about"]');
    await about.click();
    const version = page.locator('button.version-tap');
    await expect(version).toBeVisible();
    for (let tap = 0; tap < 10; tap += 1) await version.click();

    const developer = page.locator('[data-debug-id="settings.developer"]');
    await expect(developer).toBeVisible();

    await page.evaluate(() => {
      window.addEventListener('unhandledrejection', (event) => {
        if (String(event.reason).includes('set_diagnostics_monitoring')) {
          document.documentElement.dataset.diagnosticsMonitorUnhandled = String(event.reason);
        }
      });
    });
    const monitorRequestPromise = page.waitForRequest((request) =>
      request.url().endsWith('/__verenu_dev/invoke')
      && request.method() === 'POST'
      && request.postData()?.includes('"command":"set_diagnostics_monitoring"'),
    );
    await developer.click();
    const monitorRequest = await monitorRequestPromise;
    expect(monitorRequest.postDataJSON()).toEqual({ command: 'set_diagnostics_monitoring', args: { enabled: true } });
    expect((await monitorRequest.response())?.status()).toBe(403);
    const unhandledMonitorError = await page.evaluate(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
      return document.documentElement.dataset.diagnosticsMonitorUnhandled ?? '';
    });
    expect(unhandledMonitorError).toBe('');
    await page.getByRole('tab', { name: 'Developer Settings' }).click();

    const provider = page.getByRole('button', { name: 'Simulation provider' });
    await waitForPanelMotion(provider);
    await expect(provider).toHaveClass(/ui-dropdown-trigger--compact/);
    await expect(provider).not.toHaveClass(/btn-ghost/);
    await provider.evaluate((element) => element.scrollIntoView({ block: 'end', inline: 'nearest' }));
    await provider.click();

    const providerMenu = page.getByRole('listbox', { name: 'Simulation provider' });
    await waitForPanelMotion(providerMenu);
    await expect(providerMenu).toHaveClass(/ui-dropdown-menu--padded/);
    await expectMenuInsideViewport(providerMenu, page);
    const lastProviderOption = providerMenu.locator('.ui-dropdown-option').last();
    await lastProviderOption.scrollIntoViewIfNeeded();
    const lastOptionIsUncovered = await lastProviderOption.evaluate((element) => {
      const bounds = element.getBoundingClientRect();
      const hit = document.elementFromPoint(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2);
      return hit === element || element.contains(hit);
    });
    expect(lastOptionIsUncovered).toBe(true);

    await page.getByRole('tab', { name: 'Logs' }).click();
    const problems = page.getByRole('radiogroup', { name: 'Log level' }).getByRole('radio', { name: 'Problems' });
    await problems.click();
    await expect(problems).toHaveAttribute('aria-checked', 'true');

    const logSource = page.getByRole('button', { name: 'Log source' });
    await expect(logSource).toHaveClass(/ui-dropdown-trigger--compact/);
    await expect(logSource).not.toHaveClass(/btn-ghost/);
    await logSource.click();
    await expect(page.getByRole('listbox', { name: 'Log source' })).toHaveClass(/ui-dropdown-menu--padded/);
  } finally {
    await session.invoke('save_setting', { key: 'advanced_model_ui', value: initialAdvanced ?? false });
  }
});
