import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { test, expect, countWords } from './fixtures.mjs';

const ANDROID = 'Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 Chrome/131.0.0.0 Mobile Safari/537.36';
test.use({ userAgent: ANDROID, viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

const pane = page => page.locator('.pane.active');
const tab = (page, name) => page.locator('.mobile-nav').getByRole('button', { name, exact: true });
/** The same call Android's back gesture makes. */
const back = page => page.evaluate(() => window.__verenuBack('back', 0));
const sheet = page => page.locator('[aria-modal="true"]:not([inert])');

test('each tab keeps its place, and pages out of sight cannot be reached', async ({ page }) => {
  await expect(tab(page, 'Home')).toHaveAttribute('aria-current', 'page');
  await tab(page, 'Settings').click();
  await expect(pane(page)).toHaveAttribute('data-pane', 'settings');
  const scroller = () => page.evaluate(() => {
    const root = document.querySelector('.pane.active');
    const node = window.__scroller ??= [...root.querySelectorAll('*')].find(item => /auto|scroll/.test(getComputedStyle(item).overflowY));
    return node;
  });
  await scroller();
  await page.evaluate(() => {
    const filler = document.createElement('div');
    filler.style.height = '1500px';
    window.__scroller.append(filler);
    window.__scroller.scrollTop = 300;
    window.__filler = filler;
  });
  // What is on screen, not the scroll offset: a status line can arrive above, and the browser scrolls to make up for it.
  const place = () => page.evaluate(() => Math.round(window.__filler.getBoundingClientRect().top));
  const before = await place();
  await tab(page, 'Home').click();
  await expect(pane(page)).toHaveAttribute('data-pane', 'home');
  expect(await page.locator('.pane:not(.active)').evaluateAll(nodes => nodes.every(node => node.inert))).toBe(true);
  await expect.poll(() => page.locator('.pane').evaluateAll(nodes => nodes.filter(node => node.checkVisibility({ visibilityProperty: true })).length)).toBe(1);
  await tab(page, 'Settings').click();
  await expect(pane(page)).toHaveAttribute('data-pane', 'settings');
  expect(await page.evaluate(() => window.__scroller.scrollTop)).toBeGreaterThanOrEqual(300);
  expect(Math.abs(await place() - before)).toBeLessThanOrEqual(1);
});

test('back closes the popup, then the page, then goes Home', async ({ page, session }) => {
  const context = await session.invoke('create_context', { name: 'Back order', contextualFormattingOverride: null });
  try {
    await page.reload();
    await tab(page, 'Groups').click();
    await pane(page).getByRole('button', { name: /^Back order/ }).click();
    await expect(pane(page).locator('.stack')).toHaveAttribute('data-page-open', 'true');
    await page.getByRole('button', { name: 'Add app or website', exact: true }).click();
    await expect(sheet(page)).toHaveCount(1);
    await back(page);
    await expect(sheet(page)).toHaveCount(0);
    await expect(pane(page).locator('.stack')).toHaveAttribute('data-page-open', 'true');
    await back(page);
    await expect(pane(page).locator('.stack')).toHaveAttribute('data-page-open', 'false');
    await expect(pane(page)).toHaveAttribute('data-pane', 'contexts');
    await back(page);
    await expect(pane(page)).toHaveAttribute('data-pane', 'home');
  } finally { await session.invoke('delete_context', { contextId: context.id }); }
});

test('a sheet rests on the bottom edge and a pull on it closes it', async ({ page }) => {
  await tab(page, 'Settings').click();
  await page.getByRole('button', { name: 'Search settings', exact: true }).click();
  await expect(sheet(page)).toHaveCount(1);
  await expect.poll(async () => { const box = await sheet(page).boundingBox(); return Math.round(box.y + box.height); }).toBe(844);
  const box = await sheet(page).boundingBox();
  const client = await page.context().newCDPSession(page);
  const x = 195;
  const y = box.y + 14;
  await client.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] });
  for (let step = 1; step <= 12; step++) await client.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x, y: y + step * 36 }] });
  await client.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  await expect(sheet(page)).toHaveCount(0);
});

test('the dock rolls between tabs, and a page only adds Back beside its control', async ({ page }) => {
  const faces = page.locator('.dock .face');
  const search = faces.getByRole('button', { name: 'Search settings', exact: true });
  await tab(page, 'Settings').click();
  await expect(faces).toHaveCount(1);
  await expect(search).toBeVisible();
  const wide = (await search.boundingBox()).width;
  await search.evaluate(node => { window.__kept = node; });
  await pane(page).getByRole('button', { name: /^General/ }).click();
  await expect(faces.getByRole('button', { name: 'Back', exact: true })).toBeVisible();
  await expect.poll(async () => Math.round(wide - (await search.boundingBox()).width)).toBe(54);
  expect(await page.evaluate(() => window.__kept.isConnected)).toBe(true);
  await back(page);
  await expect(faces.getByRole('button', { name: 'Back', exact: true })).toHaveCount(0);
  await expect.poll(async () => Math.round((await search.boundingBox()).width)).toBe(Math.round(wide));
  // Fast taps leave one set of controls behind, and it belongs to the last tab.
  for (const name of ['Home', 'Insights', 'Groups', 'Insights', 'Settings', 'Groups']) await tab(page, name).click();
  await expect(faces).toHaveCount(1);
  await expect(faces.getByRole('button', { name: 'New group', exact: true })).toBeVisible();
});

for (const width of [390, 750]) test(`editing a group opens on the bottom edge at ${width} wide`, async ({ page, session }) => {
  const context = await session.invoke('create_context', { name: 'Sheet place', contextualFormattingOverride: null });
  try {
    await page.setViewportSize({ width, height: 808 });
    await page.reload();
    await tab(page, 'Groups').click();
    await pane(page).getByRole('button', { name: /^Sheet place/ }).click();
    await pane(page).getByRole('button', { name: 'Edit context group', exact: true }).click();
    await expect(sheet(page)).toHaveCount(1);
    await expect.poll(async () => {
      const box = await sheet(page).boundingBox();
      return [Math.round(box.y + box.height), Math.round(box.x + box.width / 2)];
    }).toEqual([808, width / 2]);
  } finally { await session.invoke('delete_context', { contextId: context.id }); }
});

for (const width of [360, 412, 700]) test(`nothing runs off the side at ${width} wide, and the dock is easy to hit`, async ({ page }) => {
  await page.setViewportSize({ width, height: 860 });
  for (const name of ['Home', 'Insights', 'Groups', 'Settings']) {
    await tab(page, name).click();
    await page.waitForTimeout(700);
    const wide = await pane(page).evaluate(root => [...root.querySelectorAll('*')].filter(node => /auto|scroll/.test(getComputedStyle(node).overflowY) && node.checkVisibility() && node.scrollWidth > node.clientWidth + 1).map(node => node.className));
    expect(wide).toEqual([]);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    const box = await tab(page, name).boundingBox();
    expect(box.width).toBeGreaterThanOrEqual(48);
    expect(box.height).toBeGreaterThanOrEqual(48);
  }
});

test('sync shows devices and one way to add one, and each sheet hands over to the next', async ({ page }) => {
  const ago = minutes => new Date(Date.now() - minutes * 60_000).toISOString();
  const peer = (uuid, name, over = {}) => ({ uuid, name, added_at: ago(9000), last_sync_at: ago(3), state: 'synced', error: null, online: true, connection_address: null, ...over });
  const status = (over = {}) => ({ this_device: { uuid: 'synthetic-this', name: 'Pocket phone', port: 48211, tailscale_ips: ['100.101.102.103'] }, listener_active: true, pairing: null, discovered: [], peers: [], last_error_hint: null, ...over });
  const set = next => page.evaluate(async value => {
    const { syncStore } = await import('/src/lib/syncStore.svelte.ts');
    syncStore.status = value;
    syncStore.loaded = true;
  }, next);
  const near = { uuid: 'synthetic-near', name: 'Kitchen laptop', addresses: [], port: 1, paired: false, last_seen_ms: 0 };

  await tab(page, 'Settings').click();
  await pane(page).getByRole('button', { name: /^Sync/ }).click();
  const sync = pane(page).locator('.sync');
  await expect(sync).toBeVisible();
  await set(status());
  await expect(sync.getByRole('status')).toContainText('No other devices yet');

  await sync.getByRole('button', { name: 'Add a device', exact: true }).click();
  const add = page.getByRole('dialog', { name: 'Add a device', exact: true });
  await expect(add.getByText('Looking for devices')).toBeVisible();
  await set(status({ discovered: [near] }));
  await expect(add.getByRole('button', { name: 'Pair with Kitchen laptop' })).toBeEnabled();
  // Back leaves the inner sheet first, and the outer one is still there.
  await add.getByRole('button', { name: /Connect through Tailscale/ }).click();
  await expect(page.getByRole('dialog', { name: 'Connect through Tailscale' })).toBeVisible();
  await back(page);
  await expect(page.getByRole('dialog', { name: 'Connect through Tailscale' })).toHaveCount(0);
  await expect(add).toBeVisible();

  await set(status({ discovered: [near], pairing: { kind: 'outgoing', phase: 'waiting_for_code', peer_uuid: near.uuid, peer_name: near.name, code: '123456', error: null } }));
  await expect(page.getByRole('img', { name: 'Pairing code 1 2 3 4 5 6' })).toBeVisible();
  await expect(add).toHaveCount(0);
  await set(status({ peers: [peer(near.uuid, near.name)] }));
  await expect(sheet(page)).toHaveCount(0);
  await expect(sync.getByText('Paired with Kitchen laptop.')).toBeVisible();

  const broken = peer('synthetic-old', 'Old laptop', { last_sync_at: ago(3 * 1440), state: 'error', reason: 'blocked', error: 'Could not connect to this device.', online: false });
  await set(status({ peers: [peer(near.uuid, near.name), broken] }));
  await sync.getByRole('button', { name: /^Old laptop/ }).click();
  const old = page.getByRole('dialog', { name: 'Old laptop', exact: true });
  await expect(old.getByText(/A firewall on this device stopped the connection/)).toBeVisible();
  await expect(old.getByRole('button', { name: 'Try again' })).toBeVisible();
  await old.getByRole('button', { name: 'Add an address' }).click();
  await expect(old.getByLabel('Tailscale address of Old laptop')).toBeFocused();
  await back(page);
  await expect(old.getByRole('button', { name: 'Try again' })).toBeVisible();
  await old.getByRole('button', { name: 'Remove device' }).click();
  await expect(page.getByRole('dialog', { name: 'Remove Old laptop?' })).toBeVisible();
  await back(page);
  await expect(old).toBeVisible();
  await back(page);
  await expect(sheet(page)).toHaveCount(0);

  // A device that was paired by address needs nothing more from anyone.
  const remote = peer('synthetic-far', 'Garden mini', { last_sync_at: null, state: 'connecting', online: false, connection_address: '100.64.0.9:48211' });
  await set(status({ peers: [broken, remote] }));
  await expect(sync.getByText('Paired with Garden mini.')).toBeVisible();
  await expect(sheet(page)).toHaveCount(0);
  await set(status({ peers: [broken, { ...remote, state: 'synced', last_sync_at: ago(0) }] }));
  await expect(sync.getByRole('button', { name: /^Garden mini/ })).toContainText('Synced just now');
  await expect(sheet(page)).toHaveCount(0);
});

test('back in a provider closes the choices first and the provider after', async ({ page, readySpeech }) => {
  void readySpeech;
  await tab(page, 'Settings').click();
  await pane(page).getByRole('button', { name: /^Models/ }).click();
  const edit = pane(page).getByRole('button', { name: 'Edit Readiness test endpoint', exact: true });
  const row = pane(page).getByRole('button', { name: /^Readiness test endpoint\./ });
  await expect(row).toBeVisible();
  if (await row.getAttribute('aria-expanded') !== 'true') await row.click();
  await edit.click();
  const editor = page.getByRole('dialog', { name: 'Edit Readiness test endpoint', exact: true });
  await editor.getByRole('button', { name: 'More options', exact: true }).click();
  await editor.getByRole('button', { name: 'Format', exact: true }).click();
  const choices = page.getByRole('dialog', { name: 'Format', exact: true });
  await expect(choices).toBeVisible();
  await back(page);
  await expect(choices).toHaveCount(0);
  await expect(editor).toBeVisible();
  await back(page);
  await expect(sheet(page)).toHaveCount(0);
});

test('a word opens its actions in a sheet, and back leaves the list of groups first', async ({ page, session }) => {
  const context = await session.invoke('create_context', { name: 'Row actions', contextualFormattingOverride: null });
  const word = await session.invoke('create_dictionary_entry', { term: 'SheetWord', contextId: context.id });
  try {
    await page.reload();
    await tab(page, 'Groups').click();
    await pane(page).getByRole('button', { name: /^Row actions/ }).click();
    await pane(page).getByRole('button', { name: 'More actions for SheetWord', exact: true }).click();
    const actions = page.getByRole('dialog', { name: 'SheetWord', exact: true });
    await expect.poll(async () => { const box = await actions.boundingBox(); return Math.round(box.y + box.height); }).toBe(844);
    await actions.getByRole('button', { name: 'Move to another group', exact: true }).click();
    await expect(page.getByRole('dialog', { name: 'Move to', exact: true })).toBeVisible();
    await expect(page.locator('.row-actions .ph-option').first()).toBeFocused();
    // The keyboard sliding away changes the window's height, and the sheet stays.
    await page.setViewportSize({ width: 390, height: 700 });
    await page.setViewportSize({ width: 390, height: 844 });
    await back(page);
    await actions.getByRole('button', { name: 'Edit', exact: true }).click();
    await expect(page.locator('#dict-term')).toHaveValue('SheetWord');
    await expect(sheet(page)).toHaveCount(1);
    await back(page);
    await expect(sheet(page)).toHaveCount(0);
    await pane(page).getByRole('button', { name: 'More actions for SheetWord', exact: true }).click();
    await actions.getByRole('button', { name: 'Delete', exact: true }).click();
    await actions.getByRole('button', { name: 'Tap again to delete it', exact: true }).click();
    await expect(pane(page).locator('.item-row')).toHaveCount(0);
    await expect(sheet(page)).toHaveCount(0);
  } finally {
    await session.invoke('remove_dictionary_entry', { id: word.id });
    await session.invoke('delete_context', { contextId: context.id });
  }
});

test('search reaches matches older than the first page', async ({ page }) => {
  let refuse = true;
  const all = Array.from({ length: 125 }, (_, i) => ({ id: 125 - i, clean_text: `Synthetic match ${125 - i}`, raw_text: '', created_at: '2026-01-02T10:00:00Z', words: 3, app_name: 'com.example.notes' }));
  await page.route('**/__verenu_dev/invoke', async route => {
    const { command, args } = route.request().postDataJSON() ?? {};
    if (command !== 'get_recent' || !args?.search) return route.continue();
    if (args.beforeId && refuse) { refuse = false; return route.fulfill({ status: 500, body: '' }); }
    const response = await route.fetch();
    await route.fulfill({ response, json: all.filter(entry => !args.beforeId || entry.id < args.beforeId).slice(0, args.limit) });
  });
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await page.getByRole('textbox', { name: 'Search your dictations' }).fill('Synthetic');
  const found = sheet(page).locator('.entry');
  await expect(found).toHaveCount(60);
  await sheet(page).getByRole('button', { name: 'Show older matches', exact: true }).click();
  await sheet(page).getByRole('button', { name: /^Could not load older matches/ }).click();
  await expect(found).toHaveCount(120);
  await sheet(page).getByRole('button', { name: 'Show older matches', exact: true }).click();
  await expect(found).toHaveCount(125);
  await expect(sheet(page).getByRole('button', { name: /older matches/ })).toHaveCount(0);
});

test('Insights keeps the way back from a context group in sight, even with a single group', async ({ page, session }) => {
  const contexts = await session.invoke('get_contexts');
  expect(contexts, 'only the group every install starts with').toHaveLength(1);
  const db = new DatabaseSync(path.join(path.dirname(process.env.VERENU_SESSION_ACCESS_FILE), 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  const row = db.prepare("INSERT INTO transcriptions(raw_text,clean_text,words,duration_ms,api_used,app_name,context_id) VALUES('Synthetic group','Synthetic group',2,1000,'fixture','synthetic-app',?) RETURNING id").get(contexts[0].id);
  countWords(db, 2);
  try {
    await page.reload();
    await tab(page, 'Insights').click();
    const scope = pane(page).getByRole('button', { name: /^Context group: / });
    await expect(pane(page).locator('[data-insight="places"]')).toBeVisible();
    await expect(scope).toHaveCount(0);
    await pane(page).locator('[data-insight="places"]').click();
    await page.locator('.contexts button').first().click();
    await back(page);
    await expect(scope).toHaveText(contexts[0].name);
    await scope.click();
    await page.getByRole('radio', { name: 'All groups' }).click();
    await expect(scope).toHaveCount(0);
  } finally {
    db.prepare('DELETE FROM transcriptions WHERE id=?').run(row.id);
    countWords(db, -2);
    db.close();
  }
});

test('the GitHub form keeps Cancel beside the box and Connect across the row below', async ({ page, session }) => {
  await session.invoke('save_setting', { key: 'github_username', value: '' });
  await page.reload();
  await tab(page, 'Settings').click();
  await pane(page).getByRole('button', { name: /^Integrations/ }).click();
  await page.getByRole('button', { name: 'Set up GitHub', exact: true }).click();
  const form = page.getByRole('region', { name: 'GitHub integration' }).locator('form');
  const input = form.getByRole('textbox', { name: 'GitHub username' });
  const cancel = form.getByRole('button', { name: 'Cancel' });
  const connect = form.getByRole('button', { name: 'Connect GitHub' });
  await input.fill('not--valid');
  // The Fold's cover screen, a common phone, and the Fold unfolded.
  for (const width of [360, 412, 800]) {
    await page.setViewportSize({ width, height: 860 });
    await expect(async () => {
      const [row, field, out, main] = await Promise.all([form.locator('.int-row'), input, cancel, connect].map(item => item.boundingBox()));
      expect(Math.abs(out.y - field.y), `Cancel beside the box at ${width}`).toBeLessThan(1);
      expect(main.y, `Connect below the box at ${width}`).toBeGreaterThan(field.y + field.height);
      expect(Math.abs(main.width - row.width), `Connect fills the row at ${width}`).toBeLessThan(1);
    }).toPass();
  }
  await input.focus();
  await page.keyboard.press('Tab');
  await expect(cancel).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(connect).toBeFocused();
  await input.press('Enter');
  await expect(form.page().getByRole('alert')).toContainText('GitHub username');
});

test('the GitHub sign-in fits, keeps its code readable, and stops on Cancel', async ({ page, session }) => {
  await session.invoke('save_setting', { key: 'github_username', value: '' });
  // A session without a stand-in for GitHub has no sign-in, so its answers are given here.
  const state = { available: true, signedIn: false, login: null, code: null, notice: null, manageUrl: 'https://github.com/settings/connections/applications/made-up' };
  let closed = 0;
  await page.route('**/__verenu_dev/invoke', async (route) => {
    const command = route.request().postDataJSON()?.command;
    if (!command?.startsWith('github_sign_')) return route.fallback();
    if (command === 'github_sign_in_start') state.code = 'WXYZ-7K2M';
    if (command === 'github_sign_in_close') { state.code = null; closed += 1; }
    await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(command === 'github_sign_in_close' ? null : state) });
  });
  await page.reload();
  await tab(page, 'Settings').click();
  await pane(page).getByRole('button', { name: /^Integrations/ }).click();
  await page.getByRole('button', { name: 'Set up GitHub', exact: true }).click();
  const row = page.getByRole('region', { name: 'GitHub integration' });
  await row.getByRole('button', { name: 'Sign in with GitHub' }).click();
  const form = row.getByRole('group', { name: 'Sign in with GitHub' });
  await expect(form.getByRole('button', { name: 'Get a code' })).toBeFocused();
  await form.getByRole('button', { name: 'Get a code' }).click();
  const [code, open, copy, cancel] = [form.locator('.code'), ...['Open GitHub', 'Copy code', 'Cancel'].map(name => form.getByRole('button', { name }))];
  await expect(open).toBeFocused();
  for (const width of [320, 360, 412, 800]) {
    await page.setViewportSize({ width, height: 860 });
    await expect(async () => {
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `no sideways scrolling at ${width}`).toBe(true);
      expect(await code.evaluate(box => box.scrollWidth <= box.clientWidth && box.clientHeight < 100), `the code is on one line at ${width}`).toBe(true);
      const [all, main, left, right] = await Promise.all([form, open, copy, cancel].map(item => item.boundingBox()));
      expect(Math.abs(main.width - all.width), `Open GitHub fills the row at ${width}`).toBeLessThan(1);
      expect(left.y, `the others are below at ${width}`).toBeGreaterThan(main.y + main.height);
      expect(Math.abs(left.y - right.y), `side by side at ${width}`).toBeLessThan(1);
    }).toPass();
  }
  const before = closed;
  await cancel.click();
  await expect(form).toHaveCount(0);
  await expect.poll(() => closed).toBeGreaterThan(before);
  await expect(page.getByRole('button', { name: 'Set up GitHub', exact: true })).toBeFocused();
});
