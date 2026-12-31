import fs from 'node:fs/promises';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { test, expect, countWords } from './fixtures.mjs';

test('history renders while its independent stats request is still pending', async ({ page, session }) => {
  const directory = path.dirname(process.env.VERENU_SESSION_ACCESS_FILE);
  const db = new DatabaseSync(path.join(directory, 'data', 'verenu.db'));
  let row;
  let releaseStats;
  const statsHeld = new Promise(resolve => { releaseStats = resolve; });
  let statsRequested;
  const requested = new Promise(resolve => { statsRequested = resolve; });
  try {
    db.exec('PRAGMA busy_timeout=5000');
    const text = 'Synthetic history loads before statistics';
    row = db.prepare('INSERT INTO transcriptions(raw_text,clean_text,words,duration_ms,api_used) VALUES(?,?,1,1000,?) RETURNING id').get(text, text, 'fixture');
    countWords(db, 1);
    const expectedStats = await session.invoke('get_stats');
    await page.route('**/__verenu_dev/invoke', async route => {
      if (route.request().postDataJSON()?.command !== 'get_stats') return route.continue();
      const response = await route.fetch();
      statsRequested();
      await statsHeld;
      await route.fulfill({ response });
    });
    await page.reload({ waitUntil: 'domcontentloaded' });
    await requested;
    await expect(page.getByText(text, { exact: true })).toBeVisible();
    releaseStats();
    // The first figure is every word so far. Today's words are one hover away.
    await expect(page.locator('.stat-line').first()).toContainText('total all-time words');
    await expect(page.locator('.stat-num').first()).toHaveText(expectedStats.total_words.toLocaleString('en-US'));
    await expect(page.locator('.stat-line').first()).toHaveAttribute('title', `${expectedStats.words_today.toLocaleString('en-US')} today`);
  } finally {
    releaseStats();
    try {
      await page.unroute('**/__verenu_dev/invoke');
    } finally {
      try {
        if (row) {
          db.prepare('DELETE FROM transcriptions WHERE id=?').run(row.id);
          countWords(db, -1);
        }
      } finally {
        db.close();
      }
    }
  }
});

test('Home stats sit in the page header on desktop and follow the title on phone widths', async ({ page }, testInfo) => {
  const directory = path.dirname(process.env.VERENU_SESSION_ACCESS_FILE);
  const manifest = JSON.parse(await fs.readFile(path.join(directory, 'session.json'), 'utf8'));
  expect(manifest.syntheticSeed, 'Use disposable public fixture data').toBe(true);
  const db = new DatabaseSync(path.join(directory, 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  const insert = db.prepare('INSERT INTO transcriptions(raw_text,clean_text,words,spoken_words,duration_ms,api_used,app_name) VALUES(?,?,10,10,4000,?,?) RETURNING id');
  const ids = [];
  try {
    for (let i = 1; i <= 60; i++) {
      const text = `Synthetic scrolling history ${i}. This public sample checks the Home layout.`;
      ids.push(insert.get(text, text, 'fixture-model', 'Synthetic app').id);
    }
    countWords(db, 600);
    await page.reload();
    await expect(page.locator('.day-row').first()).toBeVisible();
    const stats = page.locator('.stat-stack');
    if (testInfo.project.name === 'desktop') {
      const expectInHeader = async () => {
        await expect(stats).toBeVisible();
        // One reading. The page may still be easing in, and two readings would disagree.
        const { head, title, bounds, firstRow } = await stats.evaluate(node => {
          const box = element => { const { x, y, width, height } = element.getBoundingClientRect(); return { x, y, width, height }; };
          return { head: box(document.querySelector('.home-head')), title: box(document.querySelector('h1.page-h')), bounds: box(node), firstRow: box(document.querySelector('.day-row')) };
        });
        expect(bounds.x).toBeGreaterThan(title.x + title.width);
        expect(bounds.y).toBeGreaterThanOrEqual(head.y - 0.5);
        expect(bounds.y + bounds.height).toBeLessThanOrEqual(head.y + head.height + 0.5);
        expect(Math.abs(bounds.x + bounds.width - (firstRow.x + firstRow.width))).toBeLessThan(1);
        const numbers = await stats.locator('.stat-num').evaluateAll(nodes => nodes.map(node => node.getBoundingClientRect().y));
        expect(numbers).toHaveLength(3);
        expect(Math.max(...numbers) - Math.min(...numbers)).toBeLessThan(1);
      };
      await expectInHeader();
      await page.screenshot({ path: testInfo.outputPath('home-top.png') });
      await page.setViewportSize({ width: 1000, height: 800 });
      await expectInHeader();
      await page.screenshot({ path: testInfo.outputPath('home-narrow.png') });
    } else {
      await expect(stats).toBeVisible();
      const title = await page.locator('h1.page-h').boundingBox();
      const bounds = await stats.boundingBox();
      const firstRow = await page.locator('.day-row').first().boundingBox();
      expect(bounds.y).toBeGreaterThan(title.y + title.height);
      expect(bounds.y + bounds.height).toBeLessThan(firstRow.y);
      await page.screenshot({ path: testInfo.outputPath('home-phone.png') });
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  } finally {
    const remove = db.prepare('DELETE FROM transcriptions WHERE id=?');
    for (const id of ids) remove.run(id);
    if (ids.length === 60) countWords(db, -600);
    db.close();
  }
});

test('Home teaches the shortcut until the first dictation, then keeps it to one line', async ({ page, readySpeech }) => {
  const directory = path.dirname(process.env.VERENU_SESSION_ACCESS_FILE);
  const db = new DatabaseSync(path.join(directory, 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  const lesson = page.locator('.first-dictation');
  const hint = page.locator('.dictate-banner .hint');
  let row;
  try {
    await expect(page.locator('.empty-state')).toContainText('No dictations yet');
    await expect(lesson).toContainText('to dictate');
    await expect(hint).toHaveCount(0);

    const text = 'Synthetic returning user sample';
    row = db.prepare('INSERT INTO transcriptions(raw_text,clean_text,words,duration_ms,api_used) VALUES(?,?,4,1000,?) RETURNING id').get(text, text, 'fixture');
    await page.reload();
    await expect(page.getByText(text, { exact: true })).toBeVisible();
    await expect(hint).toContainText('to dictate');
    await expect(lesson).toHaveCount(0);

    // Remembered, so the next load never flashes the lesson before history arrives.
    await page.reload();
    await expect(hint).toBeVisible();
    await expect(lesson).toHaveCount(0);
  } finally {
    if (row) db.prepare('DELETE FROM transcriptions WHERE id=?').run(row.id);
    db.close();
  }
});

test('Home shows one next step while dictation setup is incomplete', async ({ page, incompleteSpeech }) => {
  const directory = path.dirname(process.env.VERENU_SESSION_ACCESS_FILE);
  const db = new DatabaseSync(path.join(directory, 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  let row;
  try {
    const text = 'Synthetic incomplete setup sample';
    row = db.prepare('INSERT INTO transcriptions(raw_text,clean_text,words,duration_ms,api_used) VALUES(?,?,4,1000,?) RETURNING id').get(text, text, 'fixture');
    await page.reload();
    await expect(page.getByText(text, { exact: true })).toBeVisible();
    await expect(page.locator('.readiness-notice')).toHaveCount(1);
    await expect(page.locator('.readiness-notice')).toContainText('Finish dictation setup');
    await expect(page.locator('.first-dictation, .dictate-banner')).toHaveCount(0);
  } finally {
    if (row) db.prepare('DELETE FROM transcriptions WHERE id=?').run(row.id);
    db.close();
  }
});

test('a delete shows a minus and takes its words off the total, and opening Home shows nothing', async ({ page, session }) => {
  const directory = path.dirname(process.env.VERENU_SESSION_ACCESS_FILE);
  const db = new DatabaseSync(path.join(directory, 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  const ids = [];
  let uuids = [];
  const total = page.locator('.stat-num').first();
  const change = page.locator('.change');
  const words = (count) => count.toLocaleString('en-US');
  try {
    const insert = db.prepare('INSERT INTO transcriptions(raw_text,clean_text,words,spoken_words,duration_ms,api_used) VALUES(?,?,?,?,4000,?) RETURNING id');
    for (const count of [12, 30, 7]) {
      const text = `Synthetic dictation of ${count} words`;
      ids.push(insert.get(text, text, count, count, 'fixture').id);
    }
    uuids = ids.map(id => db.prepare('SELECT uuid FROM transcriptions WHERE id=?').get(id).uuid);
    countWords(db, 49);
    const before = (await session.invoke('get_stats')).total_words;
    await page.reload();
    await expect(total).toHaveText(words(before));
    await expect(change).toHaveCount(0);

    const remove = async (count) => {
      const row = page.locator('.day-row', { hasText: `Synthetic dictation of ${count} words` });
      await row.hover();
      await row.getByRole('button', { name: 'More actions' }).click();
      await page.getByRole('menuitem', { name: 'Delete' }).click();
      await page.getByRole('menuitem', { name: 'Confirm delete' }).click();
    };
    await remove(12);
    await expect(change).toHaveText('−12');
    await expect(total).toHaveText(words(before - 12));
    await expect(change).toHaveCount(0);
    expect((await session.invoke('get_stats')).total_words).toBe(before - 12);

    await page.reload();
    await expect(total).toHaveText(words(before - 12));
    await expect(change).toHaveCount(0);
  } finally {
    for (const id of ids) db.prepare('DELETE FROM transcriptions WHERE id=?').run(id);
    for (const uuid of uuids) db.prepare('DELETE FROM deleted_words WHERE uuid=?').run(uuid);
    countWords(db, -49);
    db.close();
  }
});
