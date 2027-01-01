import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { test, expect, countWords } from './fixtures.mjs';

const near = (a, b, message) => expect(Math.abs(a - b), message).toBeLessThanOrEqual(0.6);
const center = (box) => ({ x: box.x + box.width / 2, y: box.y + box.height / 2 });
/** A page slides into place when it opens. Positions are only worth comparing once it has. */
const settled = (page) => page.evaluate(() => Promise.allSettled(document.getAnimations().filter((animation) => animation.effect?.getTiming().iterations !== Infinity).map((animation) => animation.finished)));

test('an emoji group lines up with the groups that have a drawn icon', async ({ page, session }) => {
  // The narrow rail shows icons only.
  await page.setViewportSize({ width: 1280, height: 820 });
  const icon = 'custom-icon:' + JSON.stringify({ kind: 'emoji', text: '🤖', background: '#333333', foreground: '#ffffff' });
  const robot = await session.invoke('create_context', { name: 'Synthetic robot', contextualFormattingDisabled: false });
  const plain = await session.invoke('create_context', { name: 'Synthetic plain', contextualFormattingDisabled: false });
  try {
    await session.invoke('update_context_settings', { contextId: robot.id, icon, tone: null, cleanupIntensity: null, customInstructions: null, contextualFormattingDisabled: false, pasteInChunks: null });
    await page.reload();
    const parts = async (id) => {
      const row = page.locator(`[data-debug-id="context.${id}"]`);
      await expect(row).toBeVisible();
      return row.evaluate((node) => {
        const box = (element) => { const { x, y, width, height } = element.getBoundingClientRect(); return { x, y, width, height }; };
        return { row: box(node), icon: box(node.querySelector('.ctx-icon')), name: box(node.querySelector('.ctx-name')) };
      });
    };
    const [emoji, drawn] = [await parts(robot.id), await parts(plain.id)];
    near(emoji.name.x, drawn.name.x, 'names start at the same place');
    near(center(emoji.icon).x, center(drawn.icon).x, 'icons share one column');
    near(center(emoji.icon).y - emoji.row.y, center(drawn.icon).y - drawn.row.y, 'icons sit at the same height');
  } finally {
    await session.invoke('delete_context', { contextId: robot.id });
    await session.invoke('delete_context', { contextId: plain.id });
  }
});

test('the sidebar holds no Style page and no memory figure', async ({ page }) => {
  await expect(page.locator('.sidebar')).not.toContainText(/Memory|Style/);
});

test('long dictations do not make the size observer loop', async ({ page }) => {
  const db = new DatabaseSync(path.join(path.dirname(process.env.VERENU_SESSION_ACCESS_FILE), 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  const insert = db.prepare('INSERT INTO transcriptions(raw_text,clean_text,words,duration_ms,api_used) VALUES(?,?,10,1000,?) RETURNING id');
  const ids = [];
  try {
    for (let i = 0; i < 80; i++) {
      const text = `Synthetic long dictation ${i}. ${'It goes on for a good while and says very little. '.repeat(i % 4 === 0 ? 30 : 1)}`;
      ids.push(insert.get(text, text, 'fixture').id);
    }
    countWords(db, 800);
    await page.addInitScript(() => { window.loops = []; addEventListener('error', (event) => { if (/ResizeObserver/.test(event.message)) window.loops.push(event.message); }); });
    await page.reload();
    await expect(page.getByRole('button', { name: 'Show all', exact: true }).first()).toBeVisible();
    for (let i = 0; i < 12; i++) {
      await page.evaluate(() => { document.querySelector('.content').scrollTop += 600; });
      await page.waitForTimeout(40);
    }
    const size = page.viewportSize();
    await page.setViewportSize({ width: size.width - 40, height: size.height });
    await page.waitForTimeout(150);
    expect(await page.evaluate(() => window.loops)).toEqual([]);
  } finally {
    const remove = db.prepare('DELETE FROM transcriptions WHERE id=?');
    for (const id of ids) remove.run(id);
    if (ids.length === 80) countWords(db, -800);
    db.close();
  }
});

test('copying a dictation answers in its row, again on every copy, and then shows the time again', async ({ page }) => {
  const db = new DatabaseSync(path.join(path.dirname(process.env.VERENU_SESSION_ACCESS_FILE), 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  const text = 'Synthetic row to copy';
  const row = db.prepare('INSERT INTO transcriptions(raw_text,clean_text,words,duration_ms,api_used) VALUES(?,?,4,1000,?) RETURNING id').get(text, text, 'fixture');
  try {
    await page.evaluate(() => { navigator.clipboard.writeText = async (value) => { window.copied = value; }; });
    await page.addInitScript(() => { navigator.clipboard.writeText = async (value) => { window.copied = value; }; });
    await page.reload();
    const entry = page.locator('.day-row').filter({ hasText: text });
    await entry.locator('.day-text').click();
    await expect(entry.locator('.copied-mark')).toContainText('Copied');
    await expect(entry.locator('.copy-wash')).toHaveCount(1);
    expect(await page.evaluate(() => window.copied)).toBe(text);
    await expect(entry.locator('.copied-mark')).toHaveCount(0, { timeout: 4000 });
    await expect(entry.locator('.day-time')).toContainText(/\d/);

    // Moving on by keyboard while "Copied" is up must not land on something hidden.
    await entry.getByRole('button', { name: 'Copy', exact: true }).focus();
    await page.keyboard.press('Enter');
    await expect(entry.locator('.copied-mark')).toBeVisible();
    await page.keyboard.press('Tab');
    await expect(entry.locator('.day-actions')).toHaveCSS('opacity', '1', { timeout: 1000 });
    await expect(entry.locator('.copied-mark')).toHaveCount(1);
    // The page's own entrance once caught menus too and held them half faded.
    await entry.hover();
    await entry.getByRole('button', { name: 'More actions' }).click();
    const menu = page.getByRole('menu', { name: 'Dictation actions' });
    await expect(menu).toBeVisible();
    expect(await menu.evaluate((node) => getComputedStyle(node).animationName)).toBe('none');
  } finally {
    db.prepare('DELETE FROM transcriptions WHERE id=?').run(row.id);
    db.close();
  }
});

test('Insights has one menu for the group and one for the period', async ({ page, session }) => {
  const group = await session.invoke('create_context', { name: 'Synthetic filter', contextualFormattingDisabled: false });
  const db = new DatabaseSync(path.join(path.dirname(process.env.VERENU_SESSION_ACCESS_FILE), 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  const text = 'Synthetic insights sample';
  const row = db.prepare('INSERT INTO transcriptions(raw_text,clean_text,words,duration_ms,api_used) VALUES(?,?,4,1000,?) RETURNING id').get(text, text, 'fixture');
  countWords(db, 4);
  try {
    await page.reload();
    await page.locator('[data-debug-id="nav.insights"]').click();
    const [groups, period] = [page.getByRole('button', { name: 'Context group', exact: true }), page.getByRole('button', { name: 'Date range', exact: true })];
    await period.click();
    await expect(page.getByRole('listbox', { name: 'Date range' }).getByRole('option')).toHaveCount(4);
    await page.keyboard.press('Escape');
    await groups.click();
    await page.getByRole('option', { name: 'Synthetic filter', exact: true }).click();
    await expect(groups).toContainText('Synthetic filter');
    await expect(page.getByText('Nothing dictated in Synthetic filter yet')).toBeVisible();
    await page.getByRole('button', { name: 'Show all context groups', exact: true }).click();
    await expect(groups).toContainText('All groups');
  } finally {
    db.prepare('DELETE FROM transcriptions WHERE id=?').run(row.id);
    countWords(db, -4);
    db.close();
    await session.invoke('delete_context', { contextId: group.id });
  }
});

test('a notice comes in from the bottom edge of the window, not from the middle of the page', async ({ page, session }) => {
  const keys = ['appearance_mode', 'custom_theme'];
  const previous = Object.fromEntries(await Promise.all(keys.map(async key => [key, await session.invoke('get_setting', { key })])));
  try {
    await page.locator('[data-debug-id="nav.settings"]').click();
    await page.locator('[data-debug-id="settings.appearance"]').click();
    await page.getByRole('button', { name: 'Tokyo Night', exact: true }).click();
    const notice = page.locator('.notices').getByRole('status').filter({ hasText: 'Switched to Tokyo Night' });
    await expect(notice).toBeVisible();
    await page.waitForTimeout(400);
    const box = await notice.boundingBox();
    expect(page.viewportSize().height - box.y - box.height).toBeLessThan(40);
  } finally {
    for (const key of keys.reverse()) await session.invoke('save_setting', { key, value: previous[key] ?? (key === 'appearance_mode' ? 'system' : null) });
  }
});

test('key caps never break inside a name and sit in no second box', async ({ page }) => {
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.general"]').click();
  const button = page.locator('.keybind-btn');
  await expect(button).toBeVisible();
  const look = await button.evaluate((node) => ({ border: getComputedStyle(node).borderTopColor, heights: [...node.querySelectorAll('kbd')].map((key) => key.getClientRects().length), tops: [...node.querySelectorAll('kbd')].map((key) => Math.round(key.getBoundingClientRect().top)) }));
  expect(look.border).toBe('rgba(0, 0, 0, 0)');
  expect(new Set(look.heights)).toEqual(new Set([1]));
  expect(new Set(look.tops).size).toBe(1);
});

test('the language menu opens toward the side with room and stays inside after a resize', async ({ page }) => {
  await page.setViewportSize({ width: 860, height: 620 });
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.general"]').click();
  await page.getByRole('button', { name: 'Spoken language', exact: true }).click();
  const menu = page.locator('#spoken-language-menu');
  const inside = async () => {
    const [box, panel] = [await menu.boundingBox(), await page.locator('.settings-page .panel:visible').last().boundingBox()];
    return box.y >= panel.y && box.y + box.height <= panel.y + panel.height;
  };
  await expect(menu).toBeVisible();
  await expect.poll(inside).toBe(true);
  await page.setViewportSize({ width: 640, height: 560 });
  await expect.poll(inside).toBe(true);
});

test('reduced motion leaves only a fade between Settings pages', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.text"]').click();
  await page.waitForTimeout(400);
  await page.evaluate(() => {
    window.moved = false;
    const look = () => {
      for (const panel of document.querySelectorAll('.settings-page .panel')) if (!['none', 'matrix(1, 0, 0, 1, 0, 0)'].includes(getComputedStyle(panel).transform)) window.moved = true;
      window.frame = requestAnimationFrame(look);
    };
    look();
  });
  await page.locator('[data-debug-id="settings.general"]').click();
  await page.waitForTimeout(400);
  expect(await page.evaluate(() => { cancelAnimationFrame(window.frame); return window.moved; })).toBe(false);
});

test('canceling a new group goes back to the page it was started from', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  await page.locator('[data-debug-id="nav.insights"]').click();
  await expect(page.locator('.page-wrapper:visible')).toHaveAttribute('data-page', 'insights');
  await page.locator('.sidebar').getByRole('button', { name: 'New context group', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'New context group', exact: true });
  await expect(dialog).toBeVisible();
  await dialog.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(dialog).toBeHidden();
  await expect(page.locator('.page-wrapper:visible').last()).toHaveAttribute('data-page', 'insights');
});

test('what the keyboard reaches in Settings stays clear of the fades', async ({ page }) => {
  await page.setViewportSize({ width: 860, height: 560 });
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.appearance"]').click();
  const panel = page.locator('.settings-page .panel:visible').last();
  await expect(panel.getByRole('button', { name: 'Create theme' })).toBeAttached();
  await page.waitForTimeout(350);
  await panel.evaluate((node) => { node.scrollTop = 0; node.querySelector('button, input, [tabindex="0"]').focus(); });
  for (let i = 0; i < 24; i++) {
    await page.keyboard.press('Tab');
    const hidden = await panel.evaluate((node) => {
      const active = document.activeElement;
      if (!node.contains(active)) return null;
      const [box, area] = [active.getBoundingClientRect(), node.getBoundingClientRect()];
      const below = box.bottom > area.bottom - 30 && node.scrollTop + node.clientHeight < node.scrollHeight - 1;
      const above = box.top < area.top + 30 && node.scrollTop > 1;
      return box.height < node.clientHeight - 80 && (below || above) ? active.getAttribute('aria-label') ?? active.textContent.trim().slice(0, 40) : null;
    });
    expect(hidden).toBeNull();
  }
});

// Home shows the banner once speech is set up, so the test brings a speech service of its own.
test('Home keeps the shortcut in a banner that follows a dictation, and the new one makes room for itself', async ({ page, readySpeech }) => {
  const emit = (name, payload) => page.evaluate(async ([name, payload]) => (await import('/src/lib/tauri.ts')).emit(name, payload), [name, payload]);
  const db = new DatabaseSync(path.join(path.dirname(process.env.VERENU_SESSION_ACCESS_FILE), 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  const row = db.prepare("INSERT INTO transcriptions(raw_text,clean_text,words,duration_ms,api_used) VALUES('Synthetic first','Synthetic first',2,1000,'fixture') RETURNING id").get();
  try {
    await page.reload();
    const banner = page.locator('.dictate-banner');
    await expect(banner.getByRole('heading', { name: /^Hold .* to dictate$/ })).toBeVisible();
    await settled(page);
    // The history heading once lay over the bottom edge of the banner.
    const { gap, covered } = await page.evaluate(() => {
      const box = document.querySelector('.dictate-banner').getBoundingClientRect();
      return {
        gap: document.querySelector('.history-toolbar').getBoundingClientRect().top - box.bottom,
        covered: !document.elementFromPoint(box.left + box.width / 2, box.bottom - 2)?.closest('.dictate-banner'),
      };
    });
    expect(covered).toBe(false);
    expect(gap).toBeGreaterThanOrEqual(8);
    expect(gap).toBeLessThanOrEqual(20);

    await emit('verenu:pill-state', { state: 'recording' });
    await expect(banner.getByRole('status')).toHaveText('Listening');
    // Leaving Home and coming back in the middle of a dictation still shows it.
    await page.locator('[data-debug-id="nav.insights"]').click();
    await expect(banner).toHaveCount(0);
    await page.locator('[data-debug-id="nav.home"]').click();
    await expect(banner.getByRole('status')).toHaveText('Listening');
    await emit('verenu:pill-state', { state: 'processing' });
    await expect(banner.getByRole('status')).toHaveText('Writing it down');
    await emit('verenu:pill-state', { state: 'idle' });
    await expect(banner.getByRole('status')).toHaveText('');
    // At rest nothing on the page keeps moving.
    await expect.poll(() => page.evaluate(() => document.getAnimations().filter((animation) => animation.effect?.getTiming().iterations === Infinity).length)).toBe(0);

    await page.evaluate(() => {
      window.heights = [];
      const watch = () => { const node = document.querySelector('.day-row'); if (node?.textContent.includes('just arrived')) window.heights.push(node.getBoundingClientRect().height); requestAnimationFrame(watch); };
      requestAnimationFrame(watch);
    });
    await emit('verenu:history-updated', { id: row.id + 1_000, clean_text: 'Synthetic one that just arrived', words: 5, created_at: new Date().toISOString(), app_name: null });
    await expect(page.locator('.day-row').first()).toContainText('just arrived');
    await expect.poll(() => page.evaluate(() => window.heights.length)).toBeGreaterThan(20);
    const heights = await page.evaluate(() => window.heights);
    expect(heights[0]).toBeLessThan(heights.at(-1) - 5);
    // It grows once and never jumps back.
    expect(heights.every((height, i) => i === 0 || height >= heights[i - 1] - 0.5)).toBe(true);
  } finally {
    db.prepare('DELETE FROM transcriptions WHERE id=?').run(row.id);
    db.close();
  }
});

test('a long dictation arrives at its full height, and a deleted one closes its gap only when motion is allowed', async ({ page }) => {
  const db = new DatabaseSync(path.join(path.dirname(process.env.VERENU_SESSION_ACCESS_FILE), 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  const add = (text) => db.prepare("INSERT INTO transcriptions(raw_text,clean_text,words,duration_ms,api_used) VALUES(?,?,2,1000,'fixture') RETURNING id").get(text, text).id;
  const ids = ['Synthetic kept', 'Synthetic gone quietly', 'Synthetic gone'].map(add);
  const remove = async (text) => {
    const row = page.locator('.day-row').filter({ has: page.getByText(text, { exact: true }) });
    await row.hover();
    await row.getByRole('button', { name: 'More actions' }).click();
    await page.getByRole('menuitem', { name: 'Delete' }).click();
    await row.evaluate((node) => {
      window.sizes = [];
      const watch = () => { if (!node.isConnected) { window.sizes.push(null); return; } window.sizes.push(node.offsetHeight); requestAnimationFrame(watch); };
      watch();
    });
    await page.getByRole('menuitem', { name: 'Confirm delete', exact: true }).click();
    await expect.poll(() => page.evaluate(() => window.sizes.at(-1))).toBe(null);
    return page.evaluate(() => new Set(window.sizes.slice(0, -1)).size);
  };
  try {
    await page.reload();
    await expect(page.locator('.day-row').first()).toContainText('Synthetic gone');
    expect(await remove('Synthetic gone')).toBeGreaterThan(3);
    await page.emulateMedia({ reducedMotion: 'reduce' });
    expect(await remove('Synthetic gone quietly')).toBe(1);
    await page.emulateMedia({ reducedMotion: 'no-preference' });

    // "Show all" is there from the first frame, so the row does not grow again once it has opened.
    await page.evaluate(() => {
      window.offered = null;
      const watch = () => {
        const node = document.querySelector('.day-row');
        if (node?.textContent.includes('just arrived')) window.offered = !!node.querySelector('.day-more');
        else requestAnimationFrame(watch);
      };
      requestAnimationFrame(watch);
    });
    await page.evaluate(async (payload) => (await import('/src/lib/tauri.ts')).emit('verenu:history-updated', payload), {
      id: ids[2] + 1_000, clean_text: 'Synthetic long one that just arrived. '.repeat(30), words: 180, created_at: new Date().toISOString(), app_name: null,
    });
    await expect.poll(() => page.evaluate(() => window.offered)).toBe(true);
    await page.waitForTimeout(500);

    // Pressed again halfway, it turns around from the height it has, instead of growing on and snapping shut.
    const back = await page.evaluate(() => new Promise((resolve) => {
      const button = document.querySelector('.day-more');
      const text = button.parentElement.querySelector('.day-text');
      const closed = text.offsetHeight;
      const sizes = [];
      const watch = () => { sizes.push(text.offsetHeight); if (sizes.at(-1) > closed && sizes.length < 400) requestAnimationFrame(watch); else resolve(sizes); };
      button.click();
      setTimeout(() => { button.click(); requestAnimationFrame(watch); }, 80);
    }));
    expect(back.length).toBeGreaterThan(3);
    expect(back.every((height, i) => i === 0 || height <= back[i - 1] + 1)).toBe(true);
  } finally {
    for (const id of ids) db.prepare('DELETE FROM transcriptions WHERE id=?').run(id);
    db.close();
  }
});

test('the Insights overview leads from each part to its page and back', async ({ page }) => {
  const db = new DatabaseSync(path.join(path.dirname(process.env.VERENU_SESSION_ACCESS_FILE), 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  const text = 'Synthetic overview words overview words';
  const row = db.prepare("INSERT INTO transcriptions(raw_text,clean_text,words,duration_ms,api_used,app_name) VALUES(?,?,5,2000,'fixture','Synthetic app') RETURNING id").get(text, text);
  countWords(db, 5);
  try {
    await page.reload();
    await page.locator('[data-debug-id="nav.insights"]').click();
    const places = page.locator('[data-insight="places"]');
    await expect(places).toBeVisible();
    await expect(page.locator('.insights')).toContainText('By time of day');
    await expect(page.locator('.part').filter({ has: places }).last()).toContainText('Synthetic App');
    await places.click();
    await expect(page.getByRole('heading', { level: 1, name: 'Apps and sites' })).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(places).toBeFocused();
  } finally {
    db.prepare('DELETE FROM transcriptions WHERE id=?').run(row.id);
    countWords(db, -5);
    db.close();
  }
});

test('Sync explains itself once, and again when asked', async ({ page }) => {
  await page.evaluate(() => { sessionStorage.setItem('explain-sync', '1'); localStorage.removeItem('verenu-sync-explained'); });
  await page.reload();
  const openSync = async () => {
    await page.locator('[data-debug-id="nav.settings"]').click();
    await page.locator('[data-debug-id="settings.sync"]').click();
    await expect(page.getByRole('heading', { name: 'Sync', exact: true, level: 2 })).toBeVisible();
  };
  await openSync();
  const dialog = page.getByRole('dialog', { name: 'What syncs' });
  await expect(dialog).toBeVisible();
  await dialog.getByRole('button', { name: 'I understand' }).click();
  await expect(dialog).toHaveCount(0);
  await page.reload();
  await openSync();
  await page.waitForTimeout(700);
  await expect(dialog).toHaveCount(0);
  await page.getByRole('button', { name: 'What syncs', exact: true }).click();
  await expect(dialog).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
});

test('going to Settings and back never shows two pages at once', async ({ page }) => {
  await page.locator('[data-debug-id="nav.settings"]').click();
  await expect(page.locator('.settings-page')).toBeVisible();
  for (const target of ['.settings-back', '[data-debug-id="nav.settings"]']) {
    const both = await page.evaluate(async (selector) => {
      document.querySelector(selector).click();
      let frames = 0;
      const shown = (node) => {
        if (!node) return false;
        const style = getComputedStyle(node);
        return style.visibility !== 'hidden' && Number(style.opacity) > 0.01;
      };
      for (let frame = 0; frame < 40; frame++) {
        await new Promise(requestAnimationFrame);
        if (shown(document.querySelector('.settings-page')) && shown(document.querySelector('.content'))) frames++;
      }
      return frames;
    }, target);
    expect(both, target).toBe(0);
  }
});

test('search marks what matched, moves with the arrow keys, and lights the setting it opens', async ({ page }) => {
  // The narrow rail shows icons only.
  await page.setViewportSize({ width: 1280, height: 820 });
  await page.locator('[data-debug-id="nav.settings"]').click();
  const search = page.getByRole('searchbox', { name: 'Search settings' });
  await search.fill('sound');
  const results = page.locator('.settings-search-result');
  await expect(results.first()).toBeVisible();
  expect(await results.count()).toBeGreaterThan(1);
  await expect(results.first().locator('mark')).toHaveText(/sound/i);
  await expect(results.first()).toHaveAttribute('aria-selected', 'true');
  await search.press('ArrowDown');
  await expect(search).toBeFocused();
  await expect(results.nth(1)).toHaveAttribute('aria-selected', 'true');
  await expect(search).toHaveAttribute('aria-activedescendant', await results.nth(1).getAttribute('id'));
  await search.press('Enter');
  await expect(page.locator('.settings-search-hit')).toHaveCount(1);
  await expect(page.locator('.settings-search-hit')).toHaveCount(0, { timeout: 6000 });
  await search.fill('zzqx');
  await expect(page.getByText('Nothing matches')).toBeVisible();
  await search.press('Escape');
  await expect(search).toHaveValue('');
});

test('the label over a chart glides from bar to bar', async ({ page }) => {
  const db = new DatabaseSync(path.join(path.dirname(process.env.VERENU_SESSION_ACCESS_FILE), 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  const row = db.prepare('INSERT INTO transcriptions(raw_text,clean_text,words,duration_ms,api_used) VALUES(?,?,40,9000,?) RETURNING id').get('Synthetic glide', 'Synthetic glide', 'fixture');
  countWords(db, 40);
  try {
    await page.reload();
    await page.locator('[data-debug-id="nav.insights"]').click();
    const plot = page.locator('.plot').first();
    await expect(plot).toBeVisible();
    await page.waitForTimeout(900);
    const box = await plot.boundingBox();
    const tooltip = plot.locator('.chart-tooltip');
    await page.mouse.move(box.x + box.width * 0.3, box.y + box.height / 2);
    await expect(tooltip).toHaveClass(/visible/);
    await page.waitForTimeout(400);
    const from = (await tooltip.boundingBox()).x;
    await tooltip.evaluate((node) => {
      window.seen = [];
      const until = performance.now() + 600;
      const look = () => { window.seen.push(node.getBoundingClientRect().x); if (performance.now() < until) requestAnimationFrame(look); };
      requestAnimationFrame(look);
    });
    await page.mouse.move(box.x + box.width * 0.6, box.y + box.height / 2);
    await page.waitForTimeout(700);
    const to = (await tooltip.boundingBox()).x;
    expect(to).toBeGreaterThan(from + 40);
    const between = (await page.evaluate(() => window.seen)).filter((x) => x > from + 2 && x < to - 2);
    expect(new Set(between.map(Math.round)).size, 'positions on the way').toBeGreaterThan(2);
    // At the last bar it stays over the bars, clear of the value labels beside them.
    await plot.focus();
    await page.keyboard.press('End');
    await page.waitForTimeout(500);
    const covered = await plot.evaluate((node) => {
      const tip = node.querySelector('.chart-tooltip').getBoundingClientRect();
      return [...node.querySelectorAll('.tick')].filter((label) => {
        const box = label.getBoundingClientRect();
        return box.left < tip.right && box.right > tip.left && box.top < tip.bottom && box.bottom > tip.top;
      }).length;
    });
    expect(covered, 'value labels under the tooltip').toBe(0);
  } finally {
    db.prepare('DELETE FROM transcriptions WHERE id=?').run(row.id);
    countWords(db, -40);
    db.close();
  }
});

test('Set up turns into Cancel in the same place', async ({ page, session }) => {
  await session.invoke('save_setting', { key: 'github_username', value: '' });
  await page.reload();
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.integrations"]').click();
  const open = page.getByRole('button', { name: 'Set up GitHub', exact: true });
  const place = async (button) => {
    const [box, row] = [await button.boundingBox(), await page.getByRole('region', { name: 'GitHub' }).boundingBox()];
    return { right: box.x + box.width - row.x, top: box.y - row.y };
  };
  const scrolled = () => open.or(cancel).evaluate((node) => {
    let parent = node.parentElement;
    while (parent && parent.scrollHeight <= parent.clientHeight + 1) parent = parent.parentElement;
    return parent?.scrollTop ?? 0;
  });
  const cancel = page.getByRole('region', { name: 'GitHub' }).getByRole('button', { name: 'Cancel' });
  // GitHub is not the first row. With its form below the edge, focusing the field would have to scroll.
  await page.getByRole('region', { name: 'GitHub' }).evaluate((node) => node.scrollIntoView({ block: 'center' }));
  // The page has settled.
  await page.waitForTimeout(600);
  const [before, scroll] = [await place(open), await scrolled()];
  await open.evaluate((node) => node.click());
  await expect(cancel).toBeVisible();
  await page.waitForTimeout(400);
  const after = await place(cancel);
  expect(Math.abs(before.right - after.right)).toBeLessThan(1);
  expect(Math.abs(before.top - after.top)).toBeLessThan(1);
  expect(await scrolled(), 'opening the form leaves the page where it is').toBe(scroll);
  await cancel.click();
  await expect(open).toBeFocused();
});

test('clearing the settings search keeps typing in it, and Escape leaves Settings past an unfolded section', async ({ page }) => {
  // The narrow rail has no search field.
  await page.setViewportSize({ width: 1320, height: 860 });
  const settingsPage = page.locator('.settings-page');
  await page.locator('[data-debug-id="nav.settings"]').click();
  const search = page.getByRole('searchbox', { name: 'Search settings' });
  await search.fill('sound');
  await page.getByRole('button', { name: 'Clear settings search' }).click();
  await page.keyboard.type('volume');
  await expect(search).toHaveValue('volume');
  await page.keyboard.press('Escape');
  await expect(search).toHaveValue('');
  await expect(settingsPage).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(settingsPage).toHaveCount(0);

  await page.locator('[data-debug-id="nav.settings"]').click();
  // An open menu still takes Escape for itself.
  await page.locator('[data-debug-id="settings.general"]').click();
  const menu = settingsPage.locator('[aria-haspopup][aria-expanded]:visible').first();
  await menu.click();
  await expect(menu).toHaveAttribute('aria-expanded', 'true');
  await page.keyboard.press('Escape');
  await expect(menu).toHaveAttribute('aria-expanded', 'false');
  await expect(settingsPage).toBeVisible();

  await page.locator('[data-debug-id="settings.advanced"]').click();
  const more = settingsPage.getByRole('button', { name: /^More options/ });
  await more.click();
  await expect(more).toHaveAttribute('aria-expanded', 'true');
  await page.keyboard.press('Escape');
  await expect(settingsPage).toHaveCount(0);
});

test('the bars keep their place between figures, and the calendar is named after the weeks it shows', async ({ page }) => {
  const db = new DatabaseSync(path.join(path.dirname(process.env.VERENU_SESSION_ACCESS_FILE), 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  // Long enough that time saved needs wider labels than words do.
  const row = db.prepare('INSERT INTO transcriptions(raw_text,clean_text,words,duration_ms,api_used) VALUES(?,?,900000,9000000,?) RETURNING id').get('Synthetic scale', 'Synthetic scale', 'fixture');
  countWords(db, 900_000);
  try {
    await page.reload();
    await page.locator('[data-debug-id="nav.insights"]').click();
    const base = page.locator('.plot .base').first();
    // A flat line has no height, so it never counts as visible.
    await expect(base).toHaveCount(1);
    const ends = [];
    for (const figure of ['Time saved', 'Pace', 'Words']) {
      await page.getByRole('button', { name: new RegExp(`^${figure}`) }).first().click();
      ends.push(await base.getAttribute('x2'));
    }
    expect(new Set(ends).size, `plot widths ${ends}`).toBe(1);

    await page.getByRole('button', { name: /Your habits/ }).first().click();
    const calendar = page.locator('.calendar');
    const heading = page.locator('#calendar-h');
    for (const width of [1320, 760, 390]) {
      await page.setViewportSize({ width, height: 860 });
      await expect(calendar).toHaveAttribute('aria-label', width > 400 ? /the past year/ : /the past \d+ weeks/);
      await expect(heading).toHaveText(width > 400 ? 'Your year' : /^Your last \d+ weeks$/);
    }
  } finally {
    db.prepare('DELETE FROM transcriptions WHERE id=?').run(row.id);
    countWords(db, -900_000);
    db.close();
  }
});

test('Escape closes an open setup form first, wherever the focus is', async ({ page }) => {
  // The search field is only there in a wide window.
  await page.setViewportSize({ width: 1320, height: 860 });
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.integrations"]').click();
  const settingsPage = page.locator('.settings-page');
  const name = page.locator('#github-username');
  for (const leave of ['Tab', 'blur', 'search']) {
    await page.getByRole('button', { name: 'Set up GitHub' }).click();
    await name.fill('synthetic-user');
    if (leave === 'Tab') await page.keyboard.press('Tab');
    else if (leave === 'search') await page.getByRole('searchbox', { name: 'Search settings' }).click();
    else await page.evaluate(() => document.activeElement.blur());
    await expect(name).not.toBeFocused();
    await page.keyboard.press('Escape');
    await expect(name).toHaveCount(0);
    await expect(settingsPage).toBeVisible();
  }
  await page.keyboard.press('Escape');
  await expect(settingsPage).toHaveCount(0);
});

test('a new window width keeps the dictation being read in its place', async ({ page }) => {
  const db = new DatabaseSync(path.join(path.dirname(process.env.VERENU_SESSION_ACCESS_FILE), 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  const ids = [];
  const insert = db.prepare("INSERT INTO transcriptions(raw_text,clean_text,words,duration_ms,api_used) VALUES(?,?,2,1000,'fixture') RETURNING id");
  // Different lengths wrap to different heights, so a new width moves every row.
  for (let i = 0; i < 60; i += 1) { const text = `Synthetic row ${i} ${'that goes on for a while '.repeat((i * 7) % 11)}`; ids.push(insert.get(text, text).id); }
  /** The first row that starts below the sticky head, or the named one, and how far below. */
  const place = (text = null) => page.evaluate((text) => {
    const edge = document.querySelector('.history-head').getBoundingClientRect().bottom;
    const row = [...document.querySelectorAll('.day-row')].find((node) => text === null ? node.getBoundingClientRect().top >= edge - 1 : node.querySelector('.day-text').textContent === text);
    return row ? { text: row.querySelector('.day-text').textContent, offset: row.getBoundingClientRect().top - edge } : null;
  }, text);
  try {
    await page.setViewportSize({ width: 1000, height: 880 });
    await page.reload();
    await expect(page.locator('.day-row').first()).toBeVisible();
    await page.mouse.move(600, 600);
    for (let i = 0; i < 10; i += 1) { await page.mouse.wheel(0, 200); await page.waitForTimeout(40); }
    await page.waitForTimeout(300);
    // Right at the edge of the head, where being a few pixels off once picked the next row instead.
    await page.evaluate((by) => { document.querySelector('.content').scrollTop += by; }, (await place()).offset - 3);
    await page.waitForTimeout(300);
    for (const width of [760, 1300, 1000, 760, 1440, 760]) {
      const before = await place();
      await page.setViewportSize({ width, height: 880 });
      // Long enough for the rows around it to be measured again as well.
      await page.waitForTimeout(500);
      const after = await place(before.text);
      expect(after, `row still drawn at ${width}`).not.toBeNull();
      expect(Math.abs(after.offset - before.offset), `moved at ${width}`).toBeLessThan(3);
    }

    // A scroll in the same moment as the new width goes where it was sent.
    const scrollTop = () => page.evaluate(() => document.querySelector('.content').scrollTop);
    await page.evaluate(() => { document.querySelector('.content').scrollTop = 1000; });
    await page.waitForTimeout(400);
    await page.mouse.wheel(0, 1600);
    await page.setViewportSize({ width: 1300, height: 880 });
    await page.waitForTimeout(600);
    // The same rows sit higher up when the window is wider, so this is less than was scrolled. Taken back, it would be under 700.
    expect(await scrollTop()).toBeGreaterThan(1400);

    // End reaches the last row at once, although the rows down there were never measured before.
    await page.evaluate(() => { const list = document.querySelector('.content'); list.scrollTop = 850; list.tabIndex = -1; list.focus({ preventScroll: true }); });
    await page.waitForTimeout(400);
    await page.keyboard.press('End');
    await expect.poll(() => page.evaluate(() => { const list = document.querySelector('.content'); return list.scrollHeight - list.scrollTop - list.clientHeight; })).toBeLessThan(2);
  } finally {
    for (const id of ids) db.prepare('DELETE FROM transcriptions WHERE id=?').run(id);
    db.close();
  }
});

test('a chart label only glides when motion is allowed, and Sync comes to rest', async ({ page }) => {
  await page.setViewportSize({ width: 1320, height: 860 });
  const db = new DatabaseSync(path.join(path.dirname(process.env.VERENU_SESSION_ACCESS_FILE), 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  const row = db.prepare("INSERT INTO transcriptions(raw_text,clean_text,words,duration_ms,api_used) VALUES('Synthetic label','Synthetic label',900000,9000000,'fixture') RETURNING id").get();
  countWords(db, 900_000);
  try {
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await page.reload();
    await page.locator('[data-debug-id="nav.insights"]').click();
    await page.getByRole('button', { name: /Your habits/ }).first().click();
    const calendar = page.locator('.calendar');
    await calendar.scrollIntoViewIfNeeded();
    const label = calendar.locator('.chart-tooltip');
    // New colors hold every transition back for a moment after the page loads.
    await page.waitForTimeout(600);
    const moves = () => label.evaluate((node) => getComputedStyle(node).transitionProperty);
    // From a short text to a long one and back, because a growing label once kept its glide.
    for (const key of ['Home', 'End', 'Home', 'End']) {
      await calendar.focus();
      await page.keyboard.press(key);
      await page.waitForTimeout(60);
      expect(await moves()).toBe('opacity');
    }
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await expect.poll(moves).toContain('transform');
  } finally {
    db.prepare('DELETE FROM transcriptions WHERE id=?').run(row.id);
    countWords(db, -900_000);
    db.close();
  }

  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.sync"]').click();
  await expect(page.locator('.settings-page')).toBeVisible();
  const endless = () => page.evaluate(() => document.getAnimations().filter((animation) => animation.effect?.getTiming().iterations === Infinity).length);
  await expect.poll(endless).toBe(0);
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
    await page.locator('[data-debug-id="nav.insights"]').click();
    await page.locator('[data-insight="places"]').click();
    const menu = page.locator('.head-tools').getByRole('button', { name: 'Context group' });
    await expect(menu).toHaveCount(0);
    await page.locator('.contexts button').first().click();
    await expect(menu).toContainText(contexts[0].name);
    await menu.click();
    await page.getByRole('option', { name: 'All groups' }).click();
    await expect(menu).toHaveCount(0);
    // The menu is gone, so the keyboard goes on from what is next to it.
    await expect.poll(() => page.evaluate(() => Boolean(document.activeElement?.closest('.insights .head')))).toBe(true);
  } finally {
    db.prepare('DELETE FROM transcriptions WHERE id=?').run(row.id);
    countWords(db, -2);
    db.close();
  }
});

test('a filter folds the other dictations away, starts at the top, and opens the list again', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const db = new DatabaseSync(path.join(path.dirname(process.env.VERENU_SESSION_ACCESS_FILE), 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  const insert = db.prepare("INSERT INTO transcriptions(raw_text,clean_text,words,spoken_words,duration_ms,api_used,created_at) VALUES(?1,?1,4,4,2000,'fold-fixture',datetime('now', ?2)) RETURNING id");
  const ids = [];
  try {
    for (let i = 0; i < 40; i += 1) ids.push(insert.get(i % 5 === 2 ? `Quokka number ${i} waves` : `Synthetic filler row ${i}`, `-${i} minutes`).id);
    await page.reload();
    const rows = page.locator('.history-list .day-row');
    await expect(rows.first()).toBeVisible();
    await page.evaluate(() => {
      window.__moves = [];
      const animate = Element.prototype.animate;
      Element.prototype.animate = function (frames, ...rest) {
        if (this.matches('.day-row')) window.__moves.push({ gone: Boolean(this.closest('.leaving-rows')), folds: JSON.stringify(frames).includes('100% -10px') });
        return animate.call(this, frames, ...rest);
      };
    });
    const moves = () => page.evaluate(() => window.__moves.splice(0));
    const top = () => page.evaluate(() => {
      const head = document.querySelector('.history-head').getBoundingClientRect().bottom;
      return Math.round(document.querySelector('.history-list .day-row').getBoundingClientRect().top - head);
    });
    await settled(page);
    // From the middle of the list, so the results also have to come to the top.
    await page.locator('.content').evaluate((node) => { node.scrollTop = 900; });
    await expect.poll(() => page.evaluate(() => document.querySelector('.history-head').getBoundingClientRect().top)).toBeLessThan(2);
    const heading = await page.locator('.history-head').boundingBox();
    const search = page.getByLabel('Search history');
    await search.fill('quokka');
    await expect(rows).toHaveCount(8);
    await expect(page.locator('.leaving-rows')).toHaveCount(0);
    expect((await moves()).some((move) => move.gone && move.folds), 'rows that do not match fold').toBe(true);
    expect(Math.abs(await top()), 'the first result is right under the heading').toBeLessThanOrEqual(1);
    expect(Math.abs((await page.locator('.history-head').boundingBox()).y - heading.y), 'the search field stays where it is').toBeLessThanOrEqual(1);
    await search.fill('');
    await expect.poll(() => rows.count()).toBeGreaterThan(8);
    await expect(page.locator('.leaving-rows')).toHaveCount(0);
    expect((await moves()).some((move) => !move.gone && move.folds), 'the others open between them').toBe(true);
    // Nothing matches, then everything does. There is no moment that says the history is empty.
    await search.fill('zzqqxx');
    await expect(page.getByText('No matches', { exact: true })).toBeVisible();
    await page.evaluate(() => {
      window.__blank = false;
      new MutationObserver(() => { if (document.body.textContent.includes('No dictations yet')) window.__blank = true; }).observe(document.body, { childList: true, subtree: true, characterData: true });
    });
    await page.getByRole('button', { name: 'Clear filters' }).click();
    await expect(rows.first()).toBeVisible();
    expect(await page.evaluate(() => window.__blank)).toBe(false);
    // Without motion the list only fades.
    await settled(page);
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await moves();
    await search.fill('quokka');
    await expect(rows).toHaveCount(8);
    expect(await moves()).toEqual([]);
  } finally {
    await page.emulateMedia({ reducedMotion: null });
    db.prepare(`DELETE FROM transcriptions WHERE id IN (${ids.map(() => '?').join(',')})`).run(...ids);
    db.close();
  }
});

test('a row caught in the middle of folding goes on from there', async ({ page }) => {
  const looks = await page.evaluate(async () => {
    const { lookOf, playMoves } = await import('/src/lib/views/home/rearrange.ts');
    const body = document.createElement('div');
    body.style.cssText = 'position: fixed; inset: 0;';
    const row = body.appendChild(document.createElement('p'));
    document.body.append(body);
    const fold = (node, known) => playMoves(body, [{ key: 'row', kind: 'fold', from: 100, to: 40, height: 50 }], new Map([['row', node]]), known, 800, () => {});
    const ghost = () => { const node = body.querySelector('.leaving-rows > *'); for (const animation of node.getAnimations()) animation.pause(); return node; };
    fold(row, new Map());
    const first = ghost();
    for (const animation of first.getAnimations()) animation.currentTime = 200;
    const before = lookOf(first);
    first.closest('.leaving-rows').remove();
    fold(first, new Map([['row', before]]));
    const second = ghost();
    for (const animation of second.getAnimations()) animation.currentTime = 0;
    const after = lookOf(second);
    body.remove();
    return { before, after };
  });
  expect(Number(looks.before.opacity)).toBeGreaterThan(0.05);
  expect(Number(looks.before.opacity)).toBeLessThan(0.95);
  expect(looks.after).toEqual(looks.before);
});

test('a search closes the menu of a dictation, and Escape closes one thing at a time', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const db = new DatabaseSync(path.join(path.dirname(process.env.VERENU_SESSION_ACCESS_FILE), 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  const insert = db.prepare("INSERT INTO transcriptions(raw_text,clean_text,words,spoken_words,duration_ms,api_used,app_name) VALUES(?1,?1,2,2,2000,'escape-fixture',?2) RETURNING id");
  const ids = [['Synthetic heron', 'Synthetic App'], ['Synthetic otter', 'Synthetic App'], ['Synthetic third', 'Synthetic Other']].map((row) => insert.get(...row).id);
  try {
    await page.reload();
    const row = page.locator('.day-row').filter({ hasText: 'Synthetic otter' });
    await row.hover();
    await row.getByRole('button', { name: 'More actions' }).click();
    await expect(page.getByRole('menu')).toBeVisible();
    await page.keyboard.press('Control+f');
    await page.keyboard.type('heron');
    await expect(row).toHaveCount(0);
    await expect(page.getByRole('menu')).toHaveCount(0);
    await expect(page.getByLabel('Search history')).toBeFocused();
    // The app menu is open over a search. The search stays until the menu is gone.
    const apps = page.locator('.history-app-dropdown .ui-dropdown-trigger');
    await apps.click();
    await page.keyboard.press('Control+f');
    await page.keyboard.press('Escape');
    await expect(apps).toHaveAttribute('aria-expanded', 'false');
    await expect(page.getByLabel('Search history')).toHaveValue('heron');

    await page.locator('[data-debug-id="nav.insights"]').click();
    await page.locator('[data-insight="places"]').click();
    const back = page.locator('.back');
    const range = page.getByRole('button', { name: 'Date range' });
    await range.press('Enter');
    await expect(range).toHaveAttribute('aria-expanded', 'true');
    await page.keyboard.press('Escape');
    await expect(range).toHaveAttribute('aria-expanded', 'false');
    await expect(back).toBeVisible();
    await page.locator('[data-debug-id="nav.settings"]').click();
    await expect(page.locator('.settings-page')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.locator('.settings-page')).toBeHidden();
    await expect(back).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(back).toHaveCount(0);
  } finally {
    db.prepare(`DELETE FROM transcriptions WHERE id IN (${ids.map(() => '?').join(',')})`).run(...ids);
    db.close();
  }
});

test('Escape closes the custom accent editor before Settings, and Default follows the system', async ({ page, session }) => {
  await page.setViewportSize({ width: 1000, height: 820 });
  const look = { appearance_mode: 'system', accent_color: null };
  const previous = Object.fromEntries(await Promise.all(Object.keys(look).map(async (key) => [key, await session.invoke('get_setting', { key })])));
  try {
    for (const [key, value] of Object.entries(look)) await session.invoke('save_setting', { key, value });
    await page.reload();
    await page.emulateMedia({ colorScheme: 'dark' });
    await page.locator('[data-debug-id="nav.settings"]').click();
    await page.locator('[data-debug-id="settings.appearance"]').click();
    const custom = page.getByRole('button', { name: /^Custom accent color/ });
    await custom.click();
    await page.getByLabel('Accent color hex value').press('Escape');
    await expect(page.getByLabel('Accent color hex value')).toHaveCount(0);
    await expect(custom).toBeFocused();
    await expect(page.locator('.settings-page')).toBeVisible();
    const swatch = page.getByRole('radio', { name: 'Default', exact: true });
    await expect(swatch).toHaveCSS('background-color', 'rgb(255, 255, 255)');
    await page.emulateMedia({ colorScheme: 'light' });
    await expect(swatch).toHaveCSS('background-color', 'rgb(0, 0, 0)');
  } finally {
    await page.emulateMedia({ colorScheme: null });
    for (const key of Object.keys(look)) await session.invoke('save_setting', { key, value: previous[key] ?? look[key] });
  }
});

test('a settings search gives way to the list of pages when the window gets narrow, and comes back', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 820 });
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.getByLabel('Search settings', { exact: true }).fill('microphone');
  await expect(page.locator('.settings-search-result').first()).toBeVisible();
  await page.setViewportSize({ width: 720, height: 820 });
  await expect(page.locator('[data-debug-id="settings.general"]')).toBeVisible();
  // Only the icons are left, so each says what it is.
  await expect(page.getByRole('button', { name: 'Privacy', exact: true })).toHaveAttribute('title', 'Privacy');
  await page.setViewportSize({ width: 1000, height: 820 });
  await expect(page.locator('.settings-search-result').first()).toBeVisible();
});

test('the figures on Home open the part of Insights they come from, and the page name leads back', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const db = new DatabaseSync(path.join(path.dirname(process.env.VERENU_SESSION_ACCESS_FILE), 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  const row = db.prepare("INSERT INTO transcriptions(raw_text,clean_text,words,spoken_words,duration_ms,api_used,app_name) VALUES('Synthetic figures','Synthetic figures',40,40,20000,'figures-fixture','Synthetic App') RETURNING id").get();
  countWords(db, 40);
  try {
    await page.reload();
    const figure = (name) => page.locator('.stat-line').filter({ hasText: name });
    for (const [name, label] of [['wpm', 'Pace'], ['total all-time words', 'Words']]) {
      await figure(name).click();
      await expect(page.locator('.figure', { hasText: label })).toHaveAttribute('aria-pressed', 'true');
      await expect(page.locator('.figure', { hasText: label })).toBeFocused();
      await expect(page.getByRole('button', { name: 'Date range' })).toContainText('All time');
      await page.locator('[data-debug-id="nav.home"]').click();
    }
    await figure('day streak').click();
    const title = page.getByRole('heading', { name: 'Your habits', level: 1, exact: true });
    await expect(title).toBeVisible();
    await title.getByText('Your habits', { exact: true }).click();
    await expect(page.getByRole('heading', { name: 'Insights', level: 1, exact: true })).toBeVisible();
  } finally {
    db.prepare('DELETE FROM transcriptions WHERE id=?').run(row.id);
    countWords(db, -40);
    db.close();
  }
});

test('charts and highlights use the accent, white and black included', async ({ page, session }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const before = await session.invoke('get_all_settings');
  const voice = () => page.evaluate(() => {
    const probe = document.body.appendChild(document.createElement('i'));
    probe.style.color = 'var(--voice)';
    const color = getComputedStyle(probe).color;
    probe.remove();
    return color;
  });
  try {
    for (const [mode, accent, color] of [['dark', null, 'rgb(255, 255, 255)'], ['light', null, 'rgb(0, 0, 0)'], ['dark', '#D9733B', 'rgb(217, 115, 59)'], ['light', '#D9733B', 'rgb(217, 115, 59)']]) {
      await session.invoke('save_setting', { key: 'appearance_mode', value: mode });
      await session.invoke('save_setting', { key: 'accent_color', value: accent });
      await page.reload();
      await expect.poll(voice, { message: `${mode} ${accent}` }).toBe(color);
    }
  } finally {
    await session.invoke('save_setting', { key: 'appearance_mode', value: before?.appearance_mode ?? 'system' });
    await session.invoke('save_setting', { key: 'accent_color', value: before?.accent_color ?? null });
  }
});
