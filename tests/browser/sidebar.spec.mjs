import { test, expect } from './fixtures.mjs';

test.use({ deviceScaleFactor: 1.25, colorScheme: 'dark' });

test('context group add icon stays centered and opens creation', async ({ page }, testInfo) => {
  const button = page.locator('.ctx-add');
  await expect(button).toBeVisible();
  const expectCentered = async () => {
    const bounds = await button.boundingBox();
    const icon = await button.locator('svg').boundingBox();
    expect(Math.abs(icon.x + icon.width / 2 - bounds.x - bounds.width / 2)).toBeLessThan(0.5);
    expect(Math.abs(icon.y + icon.height / 2 - bounds.y - bounds.height / 2)).toBeLessThan(0.5);
  };
  await expectCentered();
  await button.hover();
  await expectCentered();
  await button.evaluate(async (element) => {
    await new Promise(requestAnimationFrame);
    await Promise.all(element.getAnimations().map((animation) => animation.finished));
  });
  await page.screenshot({ path: testInfo.outputPath('context-plus-hover.png') });
  await button.screenshot({ path: testInfo.outputPath('context-plus-detail.png'), scale: 'css' });
  await button.focus();
  await expect(button).toBeFocused();
  await expectCentered();
  await button.press('Enter');
  await expect(page.getByRole('dialog', { name: 'New context group', exact: true })).toBeVisible();
});

test('pinned context rows stay one line, and the menu button takes the place of the pin', async ({ page, session }, testInfo) => {
  const pinned = await session.invoke('create_context', { name: 'Synthetic pinned row', contextualFormattingDisabled: false });
  const plain = await session.invoke('create_context', { name: 'Synthetic plain row', contextualFormattingDisabled: false });
  try {
    await session.invoke('assign_context_target', { contextId: pinned.id, executable: 'synthetic-chat.exe', appName: 'Synthetic Chat' });
    await session.invoke('assign_context_website', { contextId: pinned.id, domain: 'example.com' });
    await session.invoke('set_context_pinned', { contextId: pinned.id, pinned: true });
    await page.reload();
    const pinnedRow = page.locator(`[data-debug-id="context.${pinned.id}"]`);
    const plainRow = page.locator(`[data-debug-id="context.${plain.id}"]`);
    if (testInfo.project.name !== 'desktop') {
      await expect(pinnedRow).toBeAttached();
      return;
    }
    await expect(pinnedRow).toHaveAttribute('title', /Synthetic Chat, example\.com/);
    const pinnedBox = await pinnedRow.boundingBox();
    const plainBox = await plainRow.boundingBox();
    expect(pinnedBox.height).toBeCloseTo(plainBox.height, 0);
    const name = await pinnedRow.locator('.ctx-name').boundingBox();
    const pin = await pinnedRow.locator('.ctx-pin').boundingBox();
    expect(pin.x).toBeGreaterThanOrEqual(name.x + name.width);
    expect(Math.abs(pin.y + pin.height / 2 - (name.y + name.height / 2))).toBeLessThan(1);
    await pinnedRow.hover();
    const kebab = page.getByRole('button', { name: 'More actions for Synthetic pinned row', exact: true });
    await expect(kebab).toBeVisible();
    const kebabBox = await kebab.boundingBox();
    expect(Math.abs(kebabBox.x + kebabBox.width / 2 - pin.x - pin.width / 2)).toBeLessThan(1);
    await expect(pinnedRow.locator('.ctx-pin')).toBeHidden();
    await page.screenshot({ path: testInfo.outputPath('context-rows.png'), clip: { x: 0, y: 0, width: 420, height: 520 } });
  } finally {
    await session.invoke('delete_context', { contextId: pinned.id });
    await session.invoke('delete_context', { contextId: plain.id });
  }
});

test('the keyboard reaches content in a few stops and moves through groups with arrow keys', async ({ page }, testInfo) => {
  // A phone has no rail.
  if (testInfo.project.name !== 'desktop') return;
  const rows = page.locator('.ctx-row');
  await expect(rows.first()).toBeVisible();
  // The test session puts its own button before the app. Start from it, where the app's first stop comes next.
  await page.getByRole('button', { name: /^Dev tests/ }).focus();
  await page.keyboard.press('Tab');
  await expect(page.getByRole('button', { name: 'Skip to content', exact: true })).toBeFocused();
  expect(await rows.evaluateAll(nodes => nodes.filter(node => node.tabIndex === 0).length)).toBe(1);

  await rows.first().focus();
  await page.keyboard.press('End');
  await expect(rows.last()).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(page.locator('[data-debug-id="nav.settings"]')).toBeFocused();
  await page.keyboard.press('Shift+Tab');
  await expect(rows.last()).toBeFocused();
  await page.keyboard.press('Home');
  await expect(rows.first()).toBeFocused();

  await page.keyboard.press('Shift+F10');
  await expect(page.getByRole('menuitem', { name: 'Edit', exact: true })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(rows.first()).toBeFocused();

  await page.getByRole('button', { name: 'Skip to content', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(page.locator('.content')).toBeFocused();
});

test('arrow keys keep the focused group clear of the fade above Settings', async ({ page, session }, testInfo) => {
  if (testInfo.project.name !== 'desktop') return;
  const made = [];
  try {
    for (let i = 1; i <= 30; i += 1) made.push(await session.invoke('create_context', { name: `Synthetic group ${i}`, contextualFormattingDisabled: false }));
    await page.reload();
    const rows = page.locator('.ctx-row');
    await expect(rows).toHaveCount(made.length + 1);
    await rows.first().focus();
    for (let i = 0; i < made.length; i += 1) {
      await page.keyboard.press('ArrowDown');
      const { room, fade } = await page.evaluate(() => {
        const list = document.querySelector('.ctx-list');
        return {
          room: list.getBoundingClientRect().bottom - document.activeElement.getBoundingClientRect().bottom,
          fade: parseFloat(getComputedStyle(list).paddingBottom),
        };
      });
      expect(room).toBeGreaterThanOrEqual(fade - 1);
    }
    await expect(rows.last()).toBeFocused();
  } finally {
    for (const context of made) await session.invoke('delete_context', { contextId: context.id });
  }
});
