import { test, expect } from './fixtures.mjs';

const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const device = (over = {}) => ({ uuid: 'synthetic-p1', name: 'Pixel Fold', added_at: ago(900), last_sync_at: ago(3), state: 'syncing', error: null, online: true, connection_address: null, route: 'lan', ...over });
const status = (...peers) => ({ this_device: { uuid: 'synthetic-this', name: 'Studio PC', port: 48211 }, listener_active: true, pairing: null, discovered: [], peers, last_error_hint: null });
const catching = (percent, records, over = {}) => device({ catch_up: { percent, records, done: false }, ...over });

const show = (page, next) => page.evaluate(async (value) => {
  const { syncStore } = await import('/src/lib/syncStore.svelte.ts');
  syncStore.status = value;
  syncStore.loaded = true;
}, next);
const isPhone = async (page) => await page.locator('html').getAttribute('data-phone') === 'true';

/** The page asks for the status by itself now and then, and must get the same one. */
async function openSync(page, first) {
  let current = first;
  await page.route('**/__verenu_dev/invoke', async (route) => {
    const { command } = route.request().postDataJSON();
    return command === 'sync_get_status' ? route.fulfill({ json: current }) : route.fallback();
  });
  await page.evaluate(async () => (await import('/src/lib/settingsNavigation.ts')).openSetupSettings('sync'));
  const set = async (next) => { current = next; await show(page, next); };
  await set(first);
  await expect(page.locator('.device').first()).toBeVisible();
  return set;
}

test('a big sync shows its progress on the device, then that it is done, and goes away', async ({ page }) => {
  const set = await openSync(page, status(catching(12, 18_310), device({ uuid: 'synthetic-p2', name: 'Kitchen laptop', state: 'synced' })));
  const row = page.locator('.device', { hasText: 'Pixel Fold' });
  const bar = page.getByRole('progressbar', { name: 'Catching up with Pixel Fold', includeHidden: true }).first();
  await expect(bar).toHaveAttribute('aria-valuenow', '12');
  await expect(page.locator('[role=progressbar]')).toHaveCount(1);
  const phone = await isPhone(page);
  await expect(row).toContainText(phone ? 'Catching up, 12%' : '12% done, 18,310 changes left');

  await set(status(catching(99, 0)));
  await expect(bar).toHaveAttribute('aria-valuenow', '99');
  await set(status(device({ state: 'synced', catch_up: { percent: 100, records: 0, done: true } })));
  await expect(row).toContainText(phone ? 'Caught up' : 'All caught up');
  await set(status(device({ state: 'synced' })));
  await expect(page.locator('[role=progressbar]')).toHaveCount(0);
  await expect(row).not.toContainText('aught up');
});

test('an unknown amount has no percent, and a failure or an absent device has no bar', async ({ page }) => {
  const set = await openSync(page, status(catching(null, 5400)));
  const row = page.locator('.device', { hasText: 'Pixel Fold' });
  const phone = await isPhone(page);
  const details = phone ? page.getByRole('dialog', { name: 'Pixel Fold' }) : row;
  await expect(row.locator('[role=progressbar]')).toHaveCount(1);
  await expect(row.locator('[role=progressbar]')).not.toHaveAttribute('aria-valuenow', /.*/);
  if (phone) await row.click();
  await expect(details).toContainText('5,400 changes so far');
  await set(status(catching(43, 7900, { state: 'offline', reason: 'offline', error: 'Synthetic', online: false, route: null })));
  await expect(page.locator('[role=progressbar]')).toHaveCount(0);
  await expect(details).toContainText('Stopped at 43%. Goes on by itself when Pixel Fold is back.');
  await set(status(catching(43, 7900, { state: 'error', reason: 'interrupted', error: 'Synthetic' })));
  await expect(page.locator('[role=progressbar]')).toHaveCount(0);
  await expect(details).toContainText('continues where it stopped');
});

test('two devices each have their own bar, also without motion', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await openSync(page, status(catching(20, 4000), catching(61, 1900, { uuid: 'synthetic-p2', name: 'A laptop with an extremely long device name that has to wrap somewhere' })));
  const bars = page.locator('.device [role=progressbar]');
  await expect(bars).toHaveCount(2);
  expect(await bars.evaluateAll((all) => all.map((bar) => bar.getAttribute('aria-valuenow')))).toEqual(['20', '61']);
  for (const row of await page.locator('.device').all()) expect(await row.evaluate((element) => element.scrollWidth <= element.clientWidth + 1)).toBe(true);
});
