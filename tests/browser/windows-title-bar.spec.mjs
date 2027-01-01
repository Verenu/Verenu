import { test, expect } from './fixtures.mjs';

test.use({ viewport: { width: 1320, height: 860 }, userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36 Edg/140.0.0.0' });

test('the page keeps the caption buttons free, and leaves no gap below the standard Windows title bar', async ({ page }) => {
  // App.svelte sets this from the native metrics, which a browser does not have.
  const top = async height => {
    await page.evaluate(value => document.documentElement.style.setProperty('--native-titlebar-height', value), `${height}px`);
    return page.locator('.content .page-wrapper > *').first().evaluate(element => parseFloat(getComputedStyle(element).paddingTop));
  };
  expect(await top(32)).toBe(42);
  expect(await top(0)).toBe(20);
  expect((await page.locator('.brand-mark').boundingBox()).y).toBeLessThanOrEqual(20);
});
