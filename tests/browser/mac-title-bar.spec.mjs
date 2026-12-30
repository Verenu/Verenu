import { test, expect } from './fixtures.mjs';

// The Mac window is never narrower than 1100px.
test.use({ viewport: { width: 1320, height: 860 }, userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)' });

test('the macOS sidebar leaves room for the traffic lights, and the top of the window drags', async ({ page }) => {
  // The lights end 24px from the top.
  expect((await page.locator('.brand-mark').boundingBox()).y).toBeGreaterThan(32);
  const dragged = (x, y) => page.evaluate(([left, top]) => {
    const hit = document.elementFromPoint(left, top);
    const region = hit?.closest('[data-tauri-drag-region]');
    return !!region && (region.dataset.tauriDragRegion === 'deep' || region === hit);
  }, [x, y]);
  for (const [x, y] of [[100, 18], [28, 52], [70, 52], [700, 10], [1300, 10]]) expect(await dragged(x, y), `${x}, ${y}`).toBe(true);
  // Only that strip drags. The first row below the logo is still a button.
  const home = await page.locator('[data-debug-id="nav.home"]').boundingBox();
  expect(await dragged(home.x + 20, home.y + 10)).toBe(false);
  // Settings covers the page, and its top drags too.
  await page.locator('[data-debug-id="nav.settings"]').click();
  await expect(page.locator('.settings-page')).toBeVisible();
  expect(await dragged(700, 10)).toBe(true);
});
