import { test, expect } from './fixtures.mjs';

const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const snapshot = (overrides = {}) => ({
  this_device: { uuid: 'synthetic-this', name: 'Studio PC', port: 48211, tailscale_ips: ['100.101.102.103'] },
  listener_active: true,
  pairing: null,
  discovered: [{ uuid: 'synthetic-near', name: 'Kitchen laptop', addresses: [], port: 1, paired: false, last_seen_ms: 0 }],
  peers: [
    { uuid: 'synthetic-p1', name: 'Pixel Fold', added_at: ago(900), last_sync_at: ago(3), state: 'synced', error: null, online: true, connection_address: '100.64.0.7:48211', route: 'tailscale' },
    { uuid: 'synthetic-p2', name: 'Synthetic laptop with an extremely long device name that must wrap cleanly', added_at: ago(900), last_sync_at: ago(240), state: 'offline', reason: 'offline', error: 'Could not reach this device.', online: false, connection_address: null },
  ],
  last_error_hint: null,
  ...overrides,
});

async function openSync(page, status = snapshot()) {
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.evaluate(async (next) => {
    const { appStore } = await import('/src/lib/stores.ts');
    const { syncStore } = await import('/src/lib/syncStore.svelte.ts');
    appStore.settingsSection = 'sync';
    syncStore.status = next;
    syncStore.loaded = true;
  }, status);
  await expect(page.getByRole('heading', { name: 'Sync', exact: true, level: 2 })).toBeVisible();
}

const setStatus = (page, status) => page.evaluate(async (next) => {
  const { syncStore } = await import('/src/lib/syncStore.svelte.ts');
  syncStore.status = next;
}, status);

const fitsWidth = (locator) => locator.evaluate((element) => {
  const box = element.getBoundingClientRect();
  const overflowing = [...element.querySelectorAll('*')].filter((child) => {
    const rect = child.getBoundingClientRect();
    return rect.width > 0 && (rect.right > box.right + 1 || rect.left < box.left - 1);
  });
  return { scrolls: element.scrollWidth > element.clientWidth + 1, overflowing: overflowing.map((n) => n.className || n.tagName) };
});

test('Tailscale setup is a disclosure that copies, validates, and fits', async ({ page, context }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await openSync(page);
  const toggle = page.getByRole('button', { name: /Connect through Tailscale/ });
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  await expect(page.locator('details')).toHaveCount(0);
  await toggle.click();
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
  const panel = page.locator('#sync-setup-panel');
  await expect(panel.getByText(/verenu-sync:\/\//)).toHaveCount(0);
  await expect(panel.getByText('100.101.102.103')).toBeVisible();

  const pair = panel.getByRole('button', { name: 'Pair', exact: true });
  await expect(pair).toBeDisabled();
  await panel.getByLabel("Paste the other device's details").fill('verenu-sync://synthetic');
  await expect(pair).toBeEnabled();

  await panel.getByRole('button', { name: 'Copy details' }).click();
  await expect(panel.getByRole('button', { name: 'Copied' })).toBeVisible();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe('verenu-sync://synthetic-this@100.101.102.103:48211');
  await expect(panel.getByRole('button', { name: 'Copy details' })).toBeVisible({ timeout: 4000 });

  await page.getByRole('button', { name: 'Not showing up?' }).click();
  await expect(page.locator('#sync-tips').getByText(/Open Settings > Sync on both devices/)).toBeVisible();
  await expect(page.locator('#sync-tips').getByText(/TCP and UDP port 48211/)).toBeVisible();
  const fit = await fitsWidth(page.locator('[data-setting-target="sync-tailscale"]'));
  expect(fit, 'Setup fits its container').toEqual({ scrolls: false, overflowing: [] });

  await toggle.click();
  await expect(panel).toHaveCount(0);
});

test('Setup asks for the address when none is detected', async ({ page }) => {
  await openSync(page, snapshot({ this_device: { uuid: 'synthetic-this', name: 'Studio PC', port: 48211 } }));
  await page.getByRole('button', { name: /Connect through Tailscale/ }).click();
  const panel = page.locator('#sync-setup-panel');
  const copy = panel.getByRole('button', { name: 'Copy details' });
  await expect(copy).toBeDisabled();
  await expect(panel.getByText(/Not detected/)).toBeVisible();
  await panel.getByLabel('Tailscale IPv4 address').fill('100.90.80.70');
  await expect(copy).toBeEnabled();
});

test('Connection editor opens inside its device, closes with Escape, and returns focus', async ({ page }) => {
  await openSync(page);
  const device = page.locator('.device', { hasText: 'Pixel Fold' });
  const button = device.getByRole('button', { name: 'More for Pixel Fold' });
  await button.click();
  await device.getByRole('menuitem', { name: 'Change address' }).click();
  const input = device.getByLabel('Tailscale address of Pixel Fold');
  await expect(input).toBeFocused();
  await expect(input).toHaveValue('100.64.0.7:48211');
  expect(await fitsWidth(device)).toEqual({ scrolls: false, overflowing: [] });
  await page.keyboard.press('Escape');
  await expect(input).toHaveCount(0);
  await expect(button).toBeFocused();
  await expect(page.getByRole('heading', { name: 'Sync', exact: true, level: 2 })).toBeVisible();
});

test('A device that is only asleep is not a problem, and long names fit', async ({ page }) => {
  await openSync(page);
  await expect(page.locator('.status')).toContainText('Sync is working');
  await expect(page.locator('.device').nth(1)).toContainText('Not reachable right now');
  await expect(page.locator('.device')).toHaveCount(2);
  for (const device of await page.locator('.device').all()) {
    expect(await fitsWidth(device)).toEqual({ scrolls: false, overflowing: [] });
  }
  await expect(page.locator('.device').first()).toContainText('In sync');
  await expect(page.locator('.device').first()).toContainText('Last synced 3 min ago, through Tailscale');
  await expect(page.getByText('Kitchen laptop')).toBeVisible();
});

test('A failing device names the cause and offers one next step', async ({ page }) => {
  const failing = (reason, minutes, state = 'error') => snapshot({ peers: [{ uuid: 'synthetic-p1', name: 'Old laptop', added_at: ago(90_000), last_sync_at: minutes === null ? null : ago(minutes), state, reason, error: 'Synthetic technical detail', online: false, connection_address: null }] });
  await openSync(page, failing('blocked', 3 * 1440));
  const device = page.locator('.device');
  await expect(page.locator('.status')).toContainText('Old laptop is not syncing');
  await expect(device.getByText(/A firewall on this device stopped the connection/)).toBeVisible();
  await expect(device.getByRole('button', { name: 'Try again' })).toBeVisible();
  await expect(device.getByRole('button', { name: 'Sync Old laptop now' })).toHaveCount(0);
  await device.getByRole('button', { name: 'Technical detail' }).click();
  await expect(device.locator('code')).toContainText('Synthetic technical detail');

  await setStatus(page, failing('update_here', 60));
  await expect(device.getByRole('button', { name: 'Check for updates' })).toBeVisible();
  await setStatus(page, failing('update_there', 60));
  await expect(device.getByText('Update Verenu on Old laptop, then try again.')).toBeVisible();
  await expect(device.getByRole('button', { name: 'Try again' })).toBeVisible();
  for (const reason of ['key_changed', 'not_recognized', 'key_missing']) {
    await setStatus(page, failing(reason, 60));
    await expect(device.getByRole('button', { name: 'Pair again' })).toBeVisible();
    await expect(device.getByText('Everything already synced stays.')).toBeVisible();
    expect(await fitsWidth(device)).toEqual({ scrolls: false, overflowing: [] });
  }

  // Away for a few days is still not a failure, unless the two have never met.
  await setStatus(page, failing('no_answer', 3 * 1440, 'offline'));
  await expect(page.locator('.status')).toContainText('Waiting for Old laptop');
  await expect(device.locator('.problem')).toHaveCount(0);
  await setStatus(page, failing('no_answer', null, 'offline'));
  await expect(device.getByText(/Verenu cannot tell which from here/)).toBeVisible();
  await setStatus(page, failing('no_answer', 40 * 1440, 'offline'));
  await device.getByRole('button', { name: 'Remove device' }).click();
  const dialog = page.getByRole('dialog', { name: 'Remove Old laptop?' });
  await expect(dialog.getByRole('button', { name: 'Cancel' })).toBeFocused();
});

test('A key that cannot be read says what to do and offers another try', async ({ page }) => {
  await openSync(page, snapshot({ listener_active: false, problem: 'key_unreadable' }));
  await expect(page.locator('.status')).toContainText("Verenu can't read this device's key");
  await expect(page.locator('.status')).toContainText('Your devices stay paired.');
  await expect(page.locator('.status').getByRole('button')).toHaveText(['Try again']);
  expect(await fitsWidth(page.locator('.status'))).toEqual({ scrolls: false, overflowing: [] });
});

test('Pairing dialog walks through connecting, code, and verifying', async ({ page }) => {
  await openSync(page);
  const pairing = (phase, code) => snapshot({ pairing: { kind: 'outgoing', phase, peer_uuid: 'synthetic-near', peer_name: 'Kitchen laptop', code, error: null } });
  await setStatus(page, pairing('connecting', null));
  const dialog = page.getByRole('dialog', { name: 'Pair with Kitchen laptop' });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByText('Contacting Kitchen laptop…')).toBeVisible();
  await expect(dialog.locator('.digit.placeholder')).toHaveCount(6);
  await setStatus(page, pairing('waiting_for_code', '123456'));
  await expect(dialog.getByRole('img', { name: 'Pairing code 1 2 3 4 5 6' })).toBeVisible();
  await expect(dialog.locator('.digit:not(.placeholder)')).toHaveText(['1', '2', '3', '4', '5', '6']);
  await expect(dialog.getByText(/Waiting for Kitchen laptop/)).toBeVisible();
  expect(await fitsWidth(dialog)).toEqual({ scrolls: false, overflowing: [] });
  await page.waitForTimeout(400);
  const placement = await dialog.evaluate((element) => {
    const box = element.getBoundingClientRect();
    const hit = (x) => element.contains(document.elementFromPoint(x, box.top + box.height / 2));
    return { inside: box.left >= 0 && box.right <= innerWidth, leftEdgeVisible: hit(box.left + 4), rightEdgeVisible: hit(box.right - 4) };
  });
  expect(placement).toEqual({ inside: true, leftEdgeVisible: true, rightEdgeVisible: true });
  await setStatus(page, pairing('verifying', '123456'));
  await expect(dialog.getByText('Checking the code…')).toBeVisible();
  await setStatus(page, snapshot());
  await expect(dialog).toHaveCount(0);
});

test('A newly paired device announces itself and needs nothing more', async ({ page }) => {
  await openSync(page, snapshot({ peers: [], discovered: [] }));
  await expect(page.getByText('Looking for devices with this page open')).toBeVisible();
  const fresh = { uuid: 'synthetic-new', name: 'Pixel Fold', added_at: ago(0), last_sync_at: null, state: 'connecting', error: null, online: false, connection_address: '100.64.0.7:48211' };
  await setStatus(page, snapshot({ peers: [fresh] }));
  await expect(page.getByRole('status').filter({ hasText: 'Paired with Pixel Fold.' })).toBeVisible();
  await expect(page.getByText(/One more step/)).toHaveCount(0);

  // It names the network in use, and not the address that was typed in once.
  await setStatus(page, snapshot({ peers: [{ ...fresh, state: 'synced', last_sync_at: ago(5), online: true, route: 'tailscale' }] }));
  const phone = await page.locator('html').getAttribute('data-phone') === 'true';
  if (phone) await page.locator('.device', { hasText: 'Pixel Fold' }).click();
  await expect(page.getByText(/through Tailscale/).first()).toBeVisible();
  await setStatus(page, snapshot({ peers: [{ ...fresh, state: 'synced', last_sync_at: ago(5), online: true, route: 'lan' }] }));
  await expect(page.locator('.device, [role=dialog]').getByText(/through Tailscale/)).toHaveCount(0);
});

test('Reduced motion stops looping indicators and keeps status readable', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await openSync(page, snapshot({ peers: [{ uuid: 'synthetic-p1', name: 'Pixel Fold', added_at: ago(9), last_sync_at: ago(1), state: 'syncing', error: null, online: true, connection_address: null }] }));
  const spinner = page.locator('.sync-glyph.spin');
  await expect(spinner).toHaveCount(1);
  expect(await spinner.evaluate((node) => getComputedStyle(node).animationName)).toBe('none');
  expect(await page.locator('.status .wire i').evaluate((node) => getComputedStyle(node).animationName)).toBe('none');
  await expect(page.getByText('Syncing', { exact: true }).first()).toBeVisible();
});

test('Motion plays when motion is allowed', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await openSync(page, snapshot({ peers: [{ uuid: 'synthetic-p1', name: 'Pixel Fold', added_at: ago(9), last_sync_at: ago(1), state: 'syncing', error: null, online: true, connection_address: null }] }));
  expect(await page.locator('.sync-glyph.spin').evaluate((node) => getComputedStyle(node).animationName)).toMatch(/sync-spin$/);
  const toggle = page.getByRole('button', { name: /Connect through Tailscale/ });
  await toggle.click();
  const heights = await page.evaluate(async () => {
    const panel = document.querySelector('#sync-setup-panel');
    const samples = [];
    for (let i = 0; i < 12; i += 1) {
      samples.push(Math.round(panel.getBoundingClientRect().height));
      await new Promise((resolve) => setTimeout(resolve, 30));
    }
    return samples;
  });
  expect(heights[0], 'starts collapsed').toBeLessThan(heights.at(-1));
  expect(new Set(heights).size, 'height changes over several frames').toBeGreaterThan(2);
});

test('A new pair says that silencing is on, and turning it off there is saved', async ({ page, session }) => {
  const keys = ['sync_muting_enabled', 'sync_mute_allowed'];
  const before = await session.invoke('get_all_settings');
  try {
    await openSync(page, snapshot({ peers: [] }));
    // What Rust does before it reports the pair.
    for (const key of keys) await session.invoke('save_setting', { key, value: true });
    const fresh = { uuid: 'synthetic-new', name: 'Pixel Fold', added_at: ago(0), last_sync_at: null, state: 'connecting', error: null, online: true, connection_address: null };
    await page.evaluate(async ([uuid, name]) => {
      const { syncStore } = await import('/src/lib/syncStore.svelte.ts');
      syncStore.paired = { uuid, name, muting: true };
    }, [fresh.uuid, fresh.name]);
    await setStatus(page, snapshot({ peers: [fresh] }));
    const dialog = page.getByRole('dialog', { name: 'Paired with Pixel Fold' });
    await expect(dialog.getByText('Verenu turned both of these on.')).toBeVisible();
    await expect(dialog.getByRole('button', { name: 'Done' })).toBeFocused();
    const mine = dialog.getByRole('switch', { name: 'Silence my other devices while I dictate' });
    const theirs = dialog.getByRole('switch', { name: 'Let my other devices silence this one' });
    await expect(mine).toBeChecked();
    await expect(theirs).toBeChecked();
    expect(await fitsWidth(dialog)).toEqual({ scrolls: false, overflowing: [] });
    await theirs.click();
    await expect(theirs).not.toBeChecked();
    await expect.poll(async () => { const now = await session.invoke('get_all_settings'); return keys.map((key) => now[key]); }).toEqual([true, false]);
    await dialog.getByRole('button', { name: 'Done' }).click();
    await expect(dialog).toHaveCount(0);
    // The page behind it shows the same, and does not announce the pair a second time.
    await expect(page.getByRole('switch', { name: 'Let my other devices silence this one' })).not.toBeChecked();
    await expect(page.getByText('Paired with Pixel Fold.')).toHaveCount(0);
  } finally {
    for (const key of keys) await session.invoke('save_setting', { key, value: before[key] ?? false });
  }
});

test('A device that refuses to be silenced says so on its row while silencing is on', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await session.invoke('save_setting', { key: 'sync_muting_enabled', value: true });
    const refusing = snapshot();
    refusing.peers[0].refuses_mute = true;
    await openSync(page, refusing);
    const [first, second] = [page.locator('.device').nth(0), page.locator('.device').nth(1)];
    await expect(first).toContainText('Does not let this device silence it.');
    await expect(first).toContainText('On Pixel Fold, open Settings > Sync and turn on "Let my other devices silence this one".');
    await expect(first).toContainText('In sync');
    await expect(second).not.toContainText('silence it');
    expect(await fitsWidth(first)).toEqual({ scrolls: false, overflowing: [] });
    await page.getByRole('switch', { name: 'Silence my other devices while I dictate' }).click();
    await expect(first).not.toContainText('silence it');
  } finally { await session.invoke('save_setting', { key: 'sync_muting_enabled', value: before.sync_muting_enabled ?? false }); }
});

test('A silenced device pauses what plays unless someone picks only muting', async ({ page, session }) => {
  const before = await session.invoke('get_all_settings');
  try {
    await openSync(page, snapshot());
    const choice = page.getByRole('button', { name: 'When silenced', exact: true });
    await expect(choice).toContainText('Pause media');
    await choice.click();
    await page.getByRole('option', { name: 'Only mute' }).click();
    await expect(choice).toContainText('Only mute');
    await expect.poll(async () => (await session.invoke('get_all_settings')).sync_pause_media).toBe(false);
    expect(await fitsWidth(page.locator('[data-setting-target="sync-pause-media"]'))).toEqual({ scrolls: false, overflowing: [] });
  } finally { await session.invoke('save_setting', { key: 'sync_pause_media', value: before.sync_pause_media ?? true }); }
});

const links = (...introductions) => snapshot({ discovered: [], introductions: introductions.map((link, index) => ({ uuid: `synthetic-link-${index}`, name: 'Tablet', via: 'Studio PC', state: 'known', quiet: false, ...link })) });

/** Answers the Sync commands here, with whatever status is on screen. Returns what the page sent. */
async function holdSync(page) {
  const sent = [];
  let current = links();
  await page.route('**/__verenu_dev/invoke', async (route) => {
    const { command, args } = route.request().postDataJSON();
    if (!command.startsWith('sync_')) return route.fallback();
    if (/link/.test(command)) sent.push(`${command} ${args.deviceUuid}`);
    return route.fulfill({ json: command === 'sync_get_status' ? current : null });
  });
  return { sent, show: async (status) => { current = status; await setStatus(page, status); } };
}

test('A device that another one knows can be linked, and says where the request is', async ({ page }) => {
  const sync = await holdSync(page);
  await openSync(page, links({}));
  await sync.show(links({}));
  const row = page.locator('.linkable', { hasText: 'Tablet' });
  await expect(row).toContainText('Known through Studio PC');
  await row.getByRole('button', { name: 'Link', exact: true }).click();
  await expect.poll(() => sync.sent).toEqual(['sync_link_through synthetic-link-0']);

  const states = { asked: /Asked through Studio PC.*within 7 days/, answered: /You said yes/, declined: /said no/, expired: /Nobody answered within 7 days/, gone: /can no longer link/, full: /too many requests/, unmet: /never reached each other directly/ };
  for (const [state, text] of Object.entries(states)) {
    await sync.show(links({ state, name: 'Synthetic tablet with an extremely long device name that must wrap cleanly' }));
    const waiting = page.locator('.linkable');
    await expect(waiting).toContainText(text);
    await expect(waiting.getByRole('button', { name: 'Ask again' })).toHaveCount(['asked', 'answered', 'gone'].includes(state) ? 0 : 1);
    expect(await fitsWidth(waiting), state).toEqual({ scrolls: false, overflowing: [] });
  }
  await sync.show(links({ state: 'asked' }));
  await expect(row).toContainText('Choose Link on Tablet');
  await row.getByRole('button', { name: 'Cancel the request to Tablet' }).click();
  await expect.poll(() => sync.sent.at(-1)).toBe('sync_decline_link synthetic-link-0');
});

test('One that was turned down is only offered where a device is added', async ({ page }) => {
  await openSync(page, links({ quiet: true }));
  await expect(page.getByText('Link directly')).toHaveCount(0);
  if (await page.locator('html').getAttribute('data-phone') === 'true') await page.getByRole('button', { name: 'Add a device' }).click();
  const row = page.locator('.linkable', { hasText: 'Tablet' });
  await expect(row.getByRole('button')).toHaveText(['Link']);
});

test('A request asks on any page, names who passed it on, and waits when it is closed', async ({ page }) => {
  const sync = await holdSync(page);
  await sync.show(links({ state: 'asks' }));
  const dialog = page.getByRole('dialog', { name: 'Link with Tablet?' });
  await expect(dialog).toContainText('asks through Studio PC');
  expect(await fitsWidth(dialog)).toEqual({ scrolls: false, overflowing: [] });
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  expect(sync.sent).toEqual([]);
  await openSync(page, links({ state: 'asks' }));
  await expect(page.locator('.linkable').getByRole('button', { name: 'Link', exact: true })).toBeVisible();

  // Asked again later, it is a new question.
  await sync.show(links());
  await sync.show(links({ state: 'asks' }));
  await dialog.getByRole('button', { name: 'Link', exact: true }).click();
  await expect.poll(() => sync.sent).toEqual(['sync_link_through synthetic-link-0']);
  await sync.show(links());
  await sync.show(links({ state: 'asks' }));
  await dialog.getByRole('button', { name: "Don't link" }).click();
  await expect.poll(() => sync.sent.at(-1)).toBe('sync_decline_link synthetic-link-0');
});

test('A linked device without a direct way to it says so', async ({ page }) => {
  const linked = (over) => snapshot({ peers: [{ uuid: 'synthetic-p1', name: 'Tablet', added_at: ago(5), last_sync_at: null, state: 'offline', error: null, online: false, introduced_by: 'Studio PC', ...over }] });
  await openSync(page, linked({ reason: 'no_answer', error: 'Synthetic technical detail' }));
  const device = page.locator('.device');
  await expect(device).toContainText('No direct connection yet');
  if (await page.locator('html').getAttribute('data-phone') === 'true') await device.click();
  await expect(page.getByText(/cannot reach each other directly.*Tailscale on both/)).toBeVisible();
  await expect(page.getByRole('button', { name: 'Try again' })).toBeVisible();
});
