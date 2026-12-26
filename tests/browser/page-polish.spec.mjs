import { test, expect } from './fixtures.mjs';

test.use({ reducedMotion: 'reduce', colorScheme: 'dark' });

const settledBox = async (locator) => {
  await expect(locator).toBeVisible();
  let previous = null;
  await expect.poll(async () => {
    const box = await locator.boundingBox();
    const same = previous && Math.abs(previous.x - box.x) < 0.01 && Math.abs(previous.y - box.y) < 0.01;
    previous = box;
    return same;
  }).toBe(true);
  return previous;
};

test('Home, Insights, Style, and a context group start their title at the same place', async ({ page }, testInfo) => {
  const titles = {};
  titles.home = await settledBox(page.locator('.page-wrapper[data-page="home"] h1'));
  await page.locator('[data-debug-id="nav.insights"]').click();
  titles.insights = await settledBox(page.locator('.page-wrapper[data-page="insights"] h1'));
  await page.locator('[data-debug-id="nav.style"]').click();
  titles.style = await settledBox(page.locator('.page-wrapper[data-page="style"] h1'));
  await page.locator('.ctx-row').first().click();
  titles.context = await settledBox(page.locator('.context-header h2'));
  await page.screenshot({ path: testInfo.outputPath('context-page.png') });
  for (const [name, box] of Object.entries(titles)) {
    expect(Math.abs(box.x - titles.home.x), `${name} title left edge`).toBeLessThan(1);
    expect(Math.abs(box.y - titles.home.y), `${name} title top edge`).toBeLessThan(1);
  }
});

test('Style marks exactly one cleanup level and one tone as selected', async ({ page, session }, testInfo) => {
  const original = await session.invoke('get_setting', { key: 'cleanup_intensity' });
  try {
    await session.invoke('save_setting', { key: 'cleanup_intensity', value: 'medium' });
    await page.reload();
    await page.locator('[data-debug-id="nav.style"]').click();
    const grids = page.locator('.style-grid');
    await expect(grids).toHaveCount(2);
    const dot = (card) => card.locator('.style-radio').evaluate((el) => getComputedStyle(el, '::after').opacity);
    for (const grid of await grids.all()) {
      await expect(grid.locator('.style-card[aria-pressed="true"]')).toHaveCount(1);
      await expect.poll(() => dot(grid.locator('.style-card[aria-pressed="true"]'))).toBe('1');
      expect(await dot(grid.locator('.style-card[aria-pressed="false"]').first())).toBe('0');
    }
    const cleanup = grids.first();
    await expect(cleanup.locator('.style-card[aria-pressed="true"] .style-card-title')).toHaveText('Medium');
    await cleanup.getByRole('button', { name: /^Light/ }).click();
    await expect(cleanup.locator('.style-card[aria-pressed="true"] .style-card-title')).toHaveText('Light');
    await expect(cleanup.locator('.style-card[aria-pressed="true"]')).toHaveCount(1);
    await expect.poll(() => session.invoke('get_setting', { key: 'cleanup_intensity' })).toBe('light');
    await page.screenshot({ path: testInfo.outputPath('style.png') });
  } finally { await session.invoke('save_setting', { key: 'cleanup_intensity', value: original ?? 'medium' }); }
});

test('an empty context group offers one way to add a word, and no search until there is something to search', async ({ page, session }, testInfo) => {
  const context = await session.invoke('create_context', { name: 'Synthetic empty group', contextualFormattingDisabled: false });
  let word;
  try {
    await page.reload();
    await page.locator(`[data-debug-id="context.${context.id}"]`).click();
    await expect(page.locator('.section-empty')).toHaveText('Names and terms Verenu should spell your way.');
    await expect(page.locator('.library-search')).toHaveCount(0);
    const addWord = page.getByRole('button', { name: 'Add word', exact: true });
    await expect(addWord).toHaveCount(1);
    await expect(page.getByRole('button', { name: 'Add app or website', exact: true })).toBeVisible();
    await page.screenshot({ path: testInfo.outputPath('empty-context.png') });
    await addWord.click();
    await expect(page.getByRole('dialog', { name: 'Add word', exact: true })).toBeVisible();

    word = await session.invoke('create_dictionary_entry', { term: 'SyntheticRow', mistake: null, contextId: context.id });
    await page.reload();
    await page.locator(`[data-debug-id="context.${context.id}"]`).click();
    await expect(page.locator('.item-row').filter({ hasText: 'SyntheticRow' })).toBeVisible();
    await expect(page.locator('.section-empty')).toHaveCount(0);
    const tabsBox = await settledBox(page.getByRole('tablist', { name: 'Vocabulary and snippets' }));
    const addBox = await addWord.boundingBox();
    expect(Math.abs(tabsBox.y + tabsBox.height / 2 - addBox.y - addBox.height / 2), 'tabs and add share a row').toBeLessThan(4);
  } finally {
    if (word) await session.invoke('remove_dictionary_entry', { id: word.id });
    await session.invoke('delete_context', { contextId: context.id });
  }
});

test('cleanup is one menu that saves at once and can go back to the default', async ({ page, session }, testInfo) => {
  const context = await session.invoke('create_context', { name: 'Synthetic override', contextualFormattingDisabled: false });
  const cleanup = async () => (await session.invoke('get_contexts')).find((row) => row.id === context.id).cleanup_intensity ?? null;
  try {
    await page.reload();
    await page.locator(`[data-debug-id="context.${context.id}"]`).click();
    const menu = page.getByRole('button', { name: 'Cleanup', exact: true });
    await expect(menu).toContainText('(default)');
    await menu.press('Enter');
    const choices = page.getByRole('listbox', { name: 'Cleanup', exact: true });
    await expect(choices.locator('[aria-selected="true"]')).toHaveText(/^\s*Default/);
    await choices.getByRole('option', { name: /^Strong/ }).click();
    await expect.poll(cleanup).toBe('high');
    await expect(menu).toHaveText('Strong');
    await page.screenshot({ path: testInfo.outputPath('cleanup-override.png') });
    await menu.press('Enter');
    await choices.getByRole('option', { name: /^Default/ }).press('Enter');
    await expect.poll(cleanup).toBeNull();
    await expect(menu).toContainText('(default)');
  } finally { await session.invoke('delete_context', { contextId: context.id }); }
});

test('adding an app that another group uses says so, moves it, and can be undone', async ({ page, session }) => {
  const owner = await session.invoke('create_context', { name: 'Synthetic owner', contextualFormattingDisabled: false });
  const taker = await session.invoke('create_context', { name: 'Synthetic taker', contextualFormattingDisabled: false });
  const owned = async (id) => (await session.invoke('get_context_websites')).filter((row) => row.context_id === id).map((row) => row.domain);
  try {
    await session.invoke('assign_context_website', { contextId: owner.id, domain: 'example.com' });
    await page.reload();
    await page.locator(`[data-debug-id="context.${taker.id}"]`).click();
    await page.getByRole('button', { name: 'Add app or website', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('combobox', { name: 'Search apps or type a website' }).fill('example.com');
    const option = dialog.getByRole('option', { name: /example\.com/ });
    await expect(option).toContainText('Synthetic owner');
    await option.click();
    await expect.poll(() => owned(taker.id)).toEqual(['example.com']);
    expect(await owned(owner.id)).toEqual([]);
    await dialog.getByRole('button', { name: 'Done', exact: true }).click();
    await expect(dialog).toHaveCount(0);
    await expect(page.getByRole('status').filter({ hasText: 'Moved example.com here from Synthetic owner.' })).toBeVisible();
    await page.getByRole('button', { name: 'Undo', exact: true }).click();
    await expect.poll(() => owned(owner.id)).toEqual(['example.com']);
    expect(await owned(taker.id)).toEqual([]);
  } finally {
    await session.invoke('delete_context', { contextId: owner.id });
    await session.invoke('delete_context', { contextId: taker.id });
  }
});
