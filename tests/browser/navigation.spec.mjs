import { test, expect } from './fixtures.mjs';

// Delay delivery of the real module, without substituting its response or IPC.
async function holdModule(page, filename) {
  let release;
  const held = new Promise(resolve => { release = resolve; });
  let requested;
  const started = new Promise(resolve => { requested = resolve; });
  await page.route(`**/${filename}.svelte*`, async route => {
    requested();
    await held;
    await route.continue();
  });
  return { started, release };
}

async function warmPages(page, targets) {
  for (const target of [...targets, 'home']) {
    await page.locator(`[data-debug-id="nav.${target}"]`).click();
    await expect(page.locator(`.page-wrapper[data-page="${target}"]`)).toBeVisible();
    await expect(page.locator('.page-wrapper')).toHaveCount(1);
  }
}

test('slow page imports retain the visible page and cancel superseded navigation', async ({ page }) => {
  const home = page.locator('h1.page-h').filter({ hasText: 'Welcome back' });
  await expect(home).toBeVisible();
  const held = await holdModule(page, 'Insights');
  try {
    await page.locator('[data-debug-id="nav.insights"]').click();
    await held.started;
    await expect(page.getByText('Loading page…', { exact: true })).toBeVisible();
    await expect(home).toBeVisible();
    await expect(page.locator('.page-wrapper')).toHaveCount(1);
    await expect.poll(() => home.evaluate(el => getComputedStyle(el.closest('.page-wrapper')).opacity)).toBe('1');
    await page.locator('[data-debug-id="nav.home"]').click();
    held.release();
    await expect(page.getByText('Loading page…', { exact: true })).toHaveCount(0);
    await expect(home).toBeVisible();
    await page.waitForTimeout(500);
    await expect(page.locator('.page-wrapper')).toHaveCount(1);
    await expect(page.locator('.page-wrapper h1')).toContainText('Welcome back');
    await page.locator('[data-debug-id="nav.insights"]').click();
    await expect(page.locator('.page-wrapper h1').filter({ hasText: 'Insights' })).toBeVisible();
    for (let i = 0; i < 4; i++) {
      await page.locator('[data-debug-id="nav.home"]').click();
      await page.locator('[data-debug-id="nav.insights"]').click();
    }
    await expect(page.locator('.page-wrapper')).toHaveCount(1);
    await expect(page.locator('.page-wrapper h1')).toHaveText('Insights');
  } finally { held.release(); }
});

test('Settings sections stay lazy until Settings opens', async ({ page }) => {
  let requests = 0;
  await page.route('**/GeneralSection.svelte*', async route => {
    requests++;
    await route.continue();
  });
  await page.reload();
  await expect(page.locator('h1.page-h').filter({ hasText: 'Welcome back' })).toBeVisible();
  expect(requests).toBe(0);
  await page.locator('[data-debug-id="nav.settings"]').click();
  await expect(page.getByRole('switch', { name: 'Legacy pages', exact: true })).toBeVisible();
  expect(requests).toBeGreaterThan(0);
});

test('slow Settings tabs retain the previous panel, then swap once', async ({ page }) => {
  await page.locator('[data-debug-id="nav.settings"]').click();
  await expect(page.getByRole('switch', { name: 'Legacy pages', exact: true })).toBeVisible();
  const held = await holdModule(page, 'ModelsSection');
  try {
    await page.locator('[data-debug-id="settings.models"]').click();
    await held.started;
    await expect(page.getByText('Loading settings…', { exact: true })).toBeVisible();
    await expect(page.getByRole('switch', { name: 'Legacy pages', exact: true, includeHidden: true })).toBeVisible();
    await expect(page.locator('.panel')).toHaveCount(1);
    await expect(page.locator('.panel-inner')).toHaveAttribute('inert', '');
    await expect.poll(() => page.locator('.panel').evaluate(el => getComputedStyle(el).opacity)).toBe('1');
    held.release();
    await expect(page.locator('.panel h2').filter({ hasText: 'Models & providers' })).toBeVisible();
    await expect(page.locator('.panel')).toHaveCount(1);
    await expect(page.getByText('Loading settings…', { exact: true })).toHaveCount(0);
    await expect(page.locator('.panel-inner')).not.toHaveAttribute('inert', '');
  } finally { held.release(); }
});

test('a failed page import shows recovery and navigation remains usable', async ({ page }) => {
  await page.route('**/Insights.svelte*', route => route.abort());
  await page.locator('[data-debug-id="nav.insights"]').click();
  await expect(page.getByRole('alert').filter({ hasText: "Couldn't load this view." })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Reload app', exact: true })).toBeVisible();
  await page.locator('[data-debug-id="nav.home"]').click();
  await expect(page.locator('h1.page-h').filter({ hasText: 'Welcome back' })).toBeVisible();
});

test('slow Context data fills the same tab panel without replaying its entrance', async ({ page }) => {
  let release;
  const held = new Promise(resolve => { release = resolve; });
  await page.route('**/__verenu_dev/invoke', async route => {
    if (['get_context_dictionary', 'get_context_snippets'].includes(route.request().postDataJSON().command)) await held;
    await route.continue();
  });
  try {
    await page.locator('.ctx-row').filter({ hasText: 'Everywhere' }).click();
    await expect(page.getByText('Loading this context group…')).toBeVisible();
    await expect(page.locator('.tab-panel')).toHaveCount(1);
    await page.waitForTimeout(600);
    const panel = await page.locator('.tab-panel').elementHandle();
    release();
    await expect(page.getByText('Loading this context group…')).toHaveCount(0);
    expect(await panel.evaluate(el => el.isConnected)).toBe(true);
    await expect.poll(() => panel.evaluate(el => getComputedStyle(el).opacity)).toBe('1');
    await expect.poll(() => panel.evaluate(el => el.getAnimations().filter(animation => animation.playState === 'running').length)).toBe(0);
    for (let i = 0; i < 4; i++) {
      await page.getByRole('tab', { name: /Snippets/ }).click();
      await page.getByRole('tab', { name: /Vocabulary/ }).click();
    }
    await expect(page.locator('.tab-panel')).toHaveCount(1);
    await expect(page.locator('.tab-panel')).toHaveAttribute('id', 'context-panel-vocabulary');
  } finally { release(); }
});

test('page swaps keep the screen covered and the leaving page in place', async ({ page }) => {
  await expect(page.locator('h1.page-h').filter({ hasText: 'Welcome back' })).toBeVisible();
  await warmPages(page, ['insights']);
  for (const target of ['insights', 'home', 'insights']) {
    await page.evaluate(() => {
      const content = document.querySelector('.content');
      const filler = document.createElement('div');
      filler.dataset.testFiller = '';
      filler.style.height = '1200px';
      content.querySelector('.page-wrapper').append(filler);
      content.scrollTop = 300;
      const frames = (window.__swapFrames = []);
      const loop = () => {
        const wrappers = [...content.querySelectorAll('.page-wrapper')];
        frames.push({
          opacity: wrappers.map(w => Number(getComputedStyle(w).opacity)),
          top: wrappers.length > 1 ? wrappers[0].offsetTop - content.scrollTop : null,
        });
        window.__swapRaf = requestAnimationFrame(loop);
      };
      loop();
    });
    await page.locator(`[data-debug-id="nav.${target}"]`).click();
    await page.waitForTimeout(700);
    const frames = await page.evaluate(() => { cancelAnimationFrame(window.__swapRaf); return window.__swapFrames; });
    const overlap = frames.filter(frame => frame.opacity.length > 1);
    expect(overlap.length).toBeGreaterThan(2);
    // Translucent panels stacked on the background must not leave a see-through dip.
    for (const frame of overlap) {
      const coverage = 1 - frame.opacity.reduce((rest, opacity) => rest * (1 - opacity), 1);
      expect(coverage).toBeGreaterThan(0.9);
    }
    // The leaving page keeps its on-screen position while it fades.
    const tops = overlap.map(frame => frame.top);
    expect(Math.max(...tops) - Math.min(...tops)).toBeLessThan(2);
    await expect(page.locator('.content')).toHaveJSProperty('scrollTop', 0);
  }
});

test('returning to a page mid-swap clears the scroll hold on its wrapper', async ({ page }) => {
  const home = page.locator('h1.page-h').filter({ hasText: 'Welcome back' });
  await expect(home).toBeVisible();
  await warmPages(page, ['insights']);
  await page.evaluate(() => {
    const content = document.querySelector('.content');
    const filler = document.createElement('div');
    filler.style.height = '1200px';
    content.querySelector('.page-wrapper').append(filler);
    content.scrollTop = 300;
  });
  await page.locator('[data-debug-id="nav.insights"]').click();
  await page.locator('[data-debug-id="nav.home"]').click();
  await page.waitForTimeout(700);
  await expect(page.locator('.page-wrapper')).toHaveCount(1);
  await expect(page.locator('.page-wrapper')).toHaveCSS('top', 'auto');
  await expect(page.locator('.content')).toHaveJSProperty('scrollTop', 0);
  await expect(home).toBeInViewport();
});

test('rapid navigation keeps leaving pages held and hidden from assistive tech', async ({ page }) => {
  await expect(page.locator('h1.page-h').filter({ hasText: 'Welcome back' })).toBeVisible();
  await warmPages(page, ['insights', 'style']);
  await page.evaluate(() => {
    const content = document.querySelector('.content');
    const filler = document.createElement('div');
    filler.style.height = '1200px';
    content.querySelector('.page-wrapper').append(filler);
    content.scrollTop = 300;
  });
  await page.locator('[data-debug-id="nav.insights"]').click();
  await page.locator('[data-debug-id="nav.style"]').click();
  // The first page is still fading: it must keep its place, not jump with the scroll reset.
  const held = await page.evaluate(() => {
    const first = document.querySelector('.content .page-wrapper[data-page="home"]');
    return first ? first.style.top : null;
  });
  if (held !== null) expect(held).toMatch(/^-[1-9]\d*px$/);
  await page.waitForTimeout(700);
  for (const target of ['home', 'insights', 'home', 'insights']) {
    await page.locator(`[data-debug-id="nav.${target}"]`).click();
  }
  const leaving = await page.evaluate(() =>
    [...document.querySelectorAll('.content .page-wrapper')].filter(w => w.dataset.page !== 'insights').map(w => w.getAttribute('aria-hidden')));
  for (const hidden of leaving) expect(hidden).toBe('true');
});
