import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import path from 'node:path';
import { chromium } from 'playwright';

const accessFile = process.env.VERENU_SESSION_ACCESS_FILE;
if (!accessFile) throw new Error('Set VERENU_SESSION_ACCESS_FILE to this worktree session access.json.');
const access = JSON.parse(await fs.readFile(accessFile, 'utf8'));
const base = access.localAccessUrl.split('#')[0].replace(/\/$/, '') + '/__verenu_dev';
async function invoke(command, args = {}) {
  const response = await fetch(`${base}/invoke`, { method: 'POST', headers: { Authorization: `Bearer ${access.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ command, args }) });
  assert.equal(response.status, 200, `Command failed: ${command}`);
  return response.json();
}

test('custom provider editor persists, offers task models, renames, and removes selected references', { timeout: 120_000 }, async () => {
  const browser = await chromium.launch({ headless: true });
  const before = await invoke('get_all_settings');
  const keys = ['custom_providers', 'transcription_default_model', 'cleanup_default_model', 'transcription_fallback_models', 'cleanup_fallback_models', 'transcription_provider', 'cleanup_provider', 'transcription_model', 'cleanup_model', 'transcription_models_by_provider', 'cleanup_models_by_provider', 'advanced_model_ui', 'model_picker'];
  let id;
  try {
    // The tile also warns about fallback models, so isolate the keyless primary.
    await invoke('save_setting', { key: 'transcription_fallback_models', value: [] });
    const page = await browser.newPage({ viewport: { width: 1320, height: 860 } });
    const errors = [];
    page.on('pageerror', e => errors.push(e.message));
    await page.goto(access.localAccessUrl);
    await page.getByRole('button', { name: 'Settings', exact: true }).click();
    await page.getByRole('button', { name: 'Models & providers', exact: true }).click();
    await page.locator('[data-row="add"]').click();
    await page.getByRole('dialog', { name: 'Add provider' }).getByRole('button', { name: 'More providers', exact: true }).click();
    const picker = page.getByRole('dialog', { name: 'More providers' });
    await picker.getByRole('searchbox', { name: 'Search providers' }).fill('ollama');
    await picker.getByRole('button', { name: /^Mistral/ }).waitFor({ state: 'detached' });
    await picker.getByRole('button', { name: 'My own server', exact: true }).click();
    const editor = page.getByRole('dialog', { name: 'My own server' });
    await editor.getByLabel('Name', { exact: true }).fill('Fixture endpoint');
    await editor.getByLabel(/^Address/).fill('http://localhost:8000/v1');
    await editor.getByLabel(/^Speech model/).fill('vendor/speech');
    await editor.getByLabel(/^Cleanup model/).fill('vendor/chat');
    await page.waitForTimeout(400);
    const evidence = path.join(path.dirname(accessFile), 'custom-provider-evidence');
    await fs.mkdir(evidence, { recursive: true });
    await editor.screenshot({ path: path.join(evidence, 'desktop-editor.png') });
    await page.setViewportSize({ width: 390, height: 844 });
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth), false);
    await editor.screenshot({ path: path.join(evidence, 'phone-editor.png') });
    await editor.getByRole('button', { name: 'Add provider', exact: true }).scrollIntoViewIfNeeded();
    await page.screenshot({ path: path.join(evidence, 'phone-editor-actions.png') });
    await editor.getByRole('button', { name: 'Add provider', exact: true }).click();
    await page.getByRole('status').filter({ hasText: 'Fixture endpoint added.' }).waitFor();
    const saved = await invoke('get_all_settings');
    const p = saved.custom_providers.find(p => p.name === 'Fixture endpoint');
    assert.ok(p); id = p.id;
    assert.deepEqual(p.cleanup_models, ['vendor/chat']);
    assert.equal(p.requires_key, false);
    assert.equal('api_key' in p, false);
    await page.setViewportSize({ width: 1320, height: 860 });
    await invoke('save_setting', { key: 'advanced_model_ui', value: true });
    await page.reload();
    await page.getByRole('button', { name: 'Settings', exact: true }).click();
    await page.getByRole('button', { name: 'Models & providers', exact: true }).click();
    const speech = page.locator('[data-setting-target="models-transcription"]');
    const row = page.locator(`[data-row="${id}"]`);
    await speech.getByRole('button', { name: /^Speech model:/ }).click();
    const menu = page.getByRole('menu', { name: 'Speech model' });
    const models = menu.getByRole('group', { name: 'Fixture endpoint' });
    await models.getByRole('menuitemradio', { name: 'vendor/speech', exact: true }).waitFor();
    await page.screenshot({ path: path.join(evidence, 'desktop-menu.png') });
    assert.equal(await menu.getByText('vendor/chat', { exact: true }).count(), 0);
    await models.getByRole('menuitemradio', { name: 'vendor/speech', exact: true }).click();
    await row.getByText('vendor/speech', { exact: true }).waitFor();
    assert.equal(await row.locator('.bad').count(), 0, 'Keyless selections must not request an API key');
    await page.reload();
    await page.getByRole('button', { name: 'Settings', exact: true }).click();
    await page.getByRole('button', { name: 'Models & providers', exact: true }).click();
    await row.getByText('vendor/speech', { exact: true }).waitFor();
    assert.equal(await row.locator('.bad').count(), 0, 'Keyless selection stays ready after reload');
    await row.locator('.hit').click();
    await page.getByRole('dialog', { name: 'Fixture endpoint', exact: true }).getByRole('button', { name: 'Edit', exact: true }).click();
    await page.getByLabel('Name', { exact: true }).fill('Renamed endpoint');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await page.getByRole('status').filter({ hasText: 'Renamed endpoint saved.' }).waitFor();
    assert.equal((await invoke('get_all_settings')).custom_providers.find(p => p.id === id).name, 'Renamed endpoint');
    await invoke('save_setting', { key: 'transcription_default_model', value: `${id}/vendor/speech` });
    await invoke('save_setting', { key: 'transcription_fallback_models', value: ['groq/whisper-large-v3', `${id}/vendor/other`] });
    await page.reload();
    await page.getByRole('button', { name: 'Settings', exact: true }).click();
    await page.getByRole('button', { name: 'Models & providers', exact: true }).click();
    await row.locator('.hit').click();
    await page.getByRole('dialog', { name: 'Renamed endpoint', exact: true }).getByRole('button', { name: 'Remove', exact: true }).click();
    await page.getByRole('dialog', { name: 'Remove Renamed endpoint?' }).getByRole('button', { name: 'Remove', exact: true }).click();
    await page.getByRole('status').filter({ hasText: 'Renamed endpoint is removed.' }).waitFor();
    const removed = await invoke('get_all_settings');
    assert.equal(removed.custom_providers.some(p => p.id === id), false);
    assert.equal(removed.transcription_default_model, 'groq/whisper-large-v3');
    assert.deepEqual(removed.transcription_fallback_models, []);
    assert.deepEqual(errors, []);
  } finally {
    for (const key of keys) {
      if (key === 'model_picker' || (before[key] !== undefined && before[key] !== null)) await invoke('save_setting', { key, value: before[key] ?? null });
    }
    await browser.close();
  }
});
