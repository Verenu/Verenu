import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { test, expect, countWords, androidPhone } from './fixtures.mjs';

const KEYS = ['group_suggestion_done', 'group_suggestion_shown_at', 'cleanup_enabled', 'cleanup_intensity', 'default_tone'];
const api = 'synthetic-group-suggestion';
/** The session has no speech key, which Home rightly puts first. And without other devices, Home offers to add one. */
const ANSWERS = {
  get_api_key_status: { groq: true, openai: true, google: true },
  sync_get_status: { this_device: { uuid: 'synthetic-this', name: 'Studio PC', port: 48211, tailscale_ips: [] }, listener_active: true, pairing: null, discovered: [], peers: [], last_error_hint: null },
};

/** Dictations into a mail site and a code editor, in an install that never had a group. */
async function dictated(page, session, run) {
  const db = new DatabaseSync(path.join(path.dirname(process.env.VERENU_SESSION_ACCESS_FILE), 'data', 'verenu.db'), { timeout: 15_000 });
  const saved = await session.invoke('get_all_settings');
  const before = (await session.invoke('get_contexts')).map(({ id }) => id);
  const sequence = db.prepare("SELECT seq FROM sqlite_sequence WHERE name='contexts'").get()?.seq ?? 1;
  try {
    expect(before, 'The synthetic session starts with Everywhere alone').toHaveLength(1);
    db.prepare("UPDATE sqlite_sequence SET seq=1 WHERE name='contexts'").run();
    const row = db.prepare("INSERT INTO transcriptions(raw_text,clean_text,words,spoken_words,duration_ms,api_used,app_name,website_domain) VALUES (?,?,4,4,2000,?,?,?)");
    for (let n = 0; n < 4; n++) row.run('synthetic mail words here', 'Synthetic mail words here.', api, 'chrome', 'mail.google.com');
    for (let n = 0; n < 3; n++) row.run('synthetic editor words here', 'Synthetic editor words here.', api, 'code', null);
    countWords(db, 28);
    await session.invoke('save_setting', { key: 'group_suggestion_done', value: false });
    await session.invoke('save_setting', { key: 'group_suggestion_shown_at', value: null });
    await session.invoke('save_setting', { key: 'cleanup_intensity', value: 'medium' });
    await session.invoke('save_setting', { key: 'default_tone', value: 'casual' });
    await session.invoke('save_setting', { key: 'cleanup_enabled', value: true });
    await page.route('**/__verenu_dev/invoke', async route => {
      const answer = ANSWERS[route.request().postDataJSON()?.command];
      if (!answer) return route.fallback();
      await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(answer) });
    });
    await page.reload();
    await run();
  } finally {
    for (const { id } of await session.invoke('get_contexts')) if (!before.includes(id)) await session.invoke('delete_context', { contextId: id });
    db.prepare('DELETE FROM transcriptions WHERE api_used=?').run(api);
    countWords(db, -28);
    db.prepare("UPDATE sqlite_sequence SET seq=MAX(seq,?) WHERE name='contexts'").run(sequence);
    db.close();
    for (const key of KEYS) await session.invoke('save_setting', { key, value: saved[key] ?? (key === 'group_suggestion_shown_at' ? null : key === 'cleanup_intensity' ? 'medium' : key === 'default_tone' ? 'casual' : key === 'cleanup_enabled') });
    await page.reload();
  }
}

const card = page => page.locator('.suggestion');
/** The confirmation. The offer is still fading out when it comes in. */
const added = page => page.locator('.suggestion.done');
const devices = page => page.locator('.devices-card');
const fits = page => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth);

for (const phone of [false, true]) {
  test.describe(phone ? 'the phone layout' : 'the window', () => {
    if (phone) test.use(androidPhone);

    test('offers the groups that fit, adds them with one click, and takes them back', async ({ page, session }, info) => {
      await dictated(page, session, async () => {
        await expect(card(page).getByRole('heading')).toHaveText('Give email and code their own style?');
        expect(await fits(page)).toBe(true);
        await expect(devices(page), 'One offer at a time').toHaveCount(0);
        await expect(page.locator('.dictate-banner'), 'The offer has the place of the shortcut').toHaveCount(0);
        const logo = card(page).getByRole('group', { name: 'Email', exact: true }).locator('img');
        expect(await logo.evaluate(image => image.complete && image.naturalWidth > 0)).toBe(true);
        await info.attach('offer', { body: await page.screenshot(), contentType: 'image/png' });
        await card(page).getByRole('button', { name: 'Add both', exact: true }).click();
        await expect(added(page)).toContainText('Email and Code added.');
        const groups = (await session.invoke('get_contexts')).filter(group => !group.is_everywhere);
        expect(groups.map(({ name, tone, cleanup_intensity }) => [name, tone, cleanup_intensity])).toEqual([['Email', 'formal', 'medium'], ['Code', 'casual', 'light']]);
        expect(groups.every(group => group.custom_instructions.split('\n').length === 3)).toBe(true);
        expect((await session.invoke('get_context_websites', { contextId: null })).map(({ context_id, domain }) => [context_id, domain])).toEqual([[groups[0].id, 'mail.google.com']]);
        expect((await session.invoke('get_context_targets', { contextId: null })).map(({ context_id, executable }) => [context_id, executable])).toEqual([[groups[1].id, 'code']]);
        if (!phone) await expect(page.locator('.dictate-banner')).toBeVisible();
        await info.attach('added', { body: await page.screenshot(), contentType: 'image/png' });
        await added(page).getByRole('button', { name: 'Undo', exact: true }).click();
        await expect(card(page)).toHaveCount(0);
        await expect.poll(async () => (await session.invoke('get_contexts')).length).toBe(1);
        await page.reload();
        await expect(page.getByText('Synthetic mail words here.').first()).toBeVisible();
        await page.waitForTimeout(600);
        await expect(card(page)).toBeHidden();
      });
    });

    test('takes no for an answer, also after a restart of the page', async ({ page, session }, info) => {
      await dictated(page, session, async () => {
        await expect(card(page)).toBeVisible();
        // While the offer is open, the next start does not show the other one first.
        if (phone) {
          await page.locator('.mobile-nav').getByRole('button', { name: 'Insights', exact: true }).click();
          await expect(card(page)).toBeHidden();
        }
        await page.addInitScript(() => {
          new MutationObserver(() => { if (document.querySelector('.devices-card')) window.__sawDevices = true; }).observe(document, { childList: true, subtree: true });
        });
        await page.reload();
        if (phone) await page.locator('.mobile-nav').getByRole('button', { name: 'Home', exact: true }).click();
        await expect(card(page)).toBeVisible();
        expect(await page.evaluate(() => window.__sawDevices ?? false)).toBe(false);
        await card(page).getByRole('button', { name: 'No thanks', exact: true }).click();
        await expect(card(page)).toBeHidden();
        const notice = page.locator('.notices .notice', { hasText: 'No groups added.' });
        await expect(devices(page)).toHaveCount(0);
        await info.attach('declined', { body: await page.screenshot(), contentType: 'image/png' });
        await notice.getByRole('button', { name: 'Undo', exact: true }).click();
        await expect(card(page)).toBeVisible();
        await card(page).getByRole('button', { name: 'No thanks', exact: true }).click();
        await expect.poll(() => session.invoke('get_setting', { key: 'group_suggestion_done' })).toBe(true);
        await page.reload();
        await expect(page.getByText('Synthetic mail words here.').first()).toBeVisible();
        await page.waitForTimeout(600);
        await expect(card(page)).toBeHidden();
        await expect(devices(page), 'The offer for a second device has its turn').toBeVisible();
        expect(await session.invoke('get_contexts')).toHaveLength(1);
      });
    });
  });
}
