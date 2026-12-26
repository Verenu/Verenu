import { test, expect } from './fixtures.mjs';
import fs from 'node:fs/promises';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';

const directory = path.dirname(process.env.VERENU_SESSION_ACCESS_FILE);
const RAW = 'um send the synthetic invoice Tuesday no sorry Wednesday';
// Entry and menu transitions last under 300 ms; wait so evidence shows the settled UI.
async function settledScreenshot(page, file) {
  await expect(page.getByRole('listbox')).toHaveCount(0);
  await page.waitForTimeout(700);
  await page.screenshot({ path: file });
}
const CLEAN = 'Send the synthetic invoice Tuesday, no, sorry, Wednesday.';

test('a history entry can be flagged, corrected, found by type, and removed', async ({ page, session }) => {
  const manifest = JSON.parse(await fs.readFile(path.join(directory, 'session.json'), 'utf8'));
  expect(manifest.syntheticSeed, 'Only seed an owned public fixture database').toBe(true);
  const project = test.info().project.name;
  const db = new DatabaseSync(path.join(directory, 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  db.prepare('INSERT INTO transcriptions(uuid, raw_text, clean_text, words, api_used) VALUES(?,?,?,?,?)').run(`benchmark-${project}`, RAW, CLEAN, 8, 'synthetic/speech/transcription');
  try {
    await session.invoke('import_history_to_dictation_archive');
    await page.reload();
    await page.locator('[data-debug-id="nav.settings"]').click();
    await page.locator('[data-debug-id="settings.about"]').click();
    const version = page.locator('button.version-tap');
    await expect(version).toBeVisible();
    for (let tap = 0; tap < 10; tap += 1) await version.click();
    await page.locator('[data-debug-id="settings.developer"]').click();
    await page.getByRole('tab', { name: 'Benchmark' }).click();
    const row = page.locator('.benchmark .row', { hasText: CLEAN });
    await expect(row).toContainText('Self-correction');
    await settledScreenshot(page, path.join(directory, `benchmark-list-${project}.png`));

    await row.click();
    const dialog = page.getByRole('dialog', { name: 'Benchmark case' });
    const save = dialog.getByRole('button', { name: 'Save case' });
    await expect(save).toBeDisabled();
    await dialog.getByLabel('It should have said').fill('Send the synthetic invoice Wednesday.');
    await expect(dialog).toContainText('Choose the one this answer should follow');
    await dialog.getByRole('button', { name: 'Cleanup level' }).click();
    await page.getByRole('option', { name: 'Light' }).click();
    await dialog.getByRole('button', { name: 'Tone' }).click();
    await page.getByRole('option', { name: 'Formal' }).click();
    await expect(save).toBeEnabled();
    await settledScreenshot(page, path.join(directory, `benchmark-case-${project}.png`));
    await save.click();
    await expect(dialog).toHaveCount(0);
    await expect(page.locator('.benchmark .count')).toContainText('1 case');
    await expect(row).toContainText('Bad');
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true);

    await row.click();
    await expect(dialog.getByLabel('It should have said')).toHaveValue('Send the synthetic invoice Wednesday.');
    await dialog.getByRole('button', { name: 'Remove' }).click();
    await expect(page.locator('.benchmark .count')).toContainText('0 cases');

    await page.locator('[data-debug-id="nav.back"]').click();
    const entry = page.locator('.day-row', { hasText: CLEAN });
    await entry.hover();
    await entry.getByRole('button', { name: 'More actions' }).click();
    await page.getByRole('menuitem', { name: 'View logs' }).click();
    await page.getByRole('button', { name: 'Flag cleanup' }).click();
    await expect(dialog).toContainText(RAW);
    await dialog.getByRole('button', { name: 'Cancel' }).click();
  } finally {
    await session.invoke('delete_dictation_archive');
    db.prepare('DELETE FROM transcriptions WHERE raw_text=?').run(RAW);
    db.close();
  }
});
