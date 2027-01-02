import { test, expect, androidPhone, keyProviders, openModels, phoneBack } from './fixtures.mjs';

/** On a phone each task opens a picker over the page. */
test.use(androidPhone);

for (const [index, task] of ['transcription', 'cleanup'].entries()) {
  test(`${task} picker opens promptly and stays usable during slow and failed refreshes`, async ({ page, session, cachedCatalogs }) => {
    const provider = {
      id: 'custom:12345678-1234-1234-8234-123456789014', name: 'Synthetic picker endpoint',
      protocol: 'openai', base_url: 'http://127.0.0.1:1/v1', requires_key: false,
      supports_transcription: true, supports_cleanup: true, auth_header: null,
      extra_headers: {}, body_overrides: null,
      transcription_models: ['synthetic-primary', 'synthetic-alternative'],
      cleanup_models: ['synthetic-primary', 'synthetic-alternative'],
    };
    const ids = Array.from({ length: 500 }, (_, i) => `synthetic/model-${i}`);
    const cache = structuredClone(cachedCatalogs);
    cache.openrouter.ids = ids;
    cache.openrouter.everSeen = ids;
    cache.openrouter.metadata = Object.fromEntries(ids.map(id => [id, { label: id, tasks: ['transcription', 'cleanup'] }]));
    let release;
    let requests = 0;
    await keyProviders(page, session, ['openrouter']);
    const primary = `${provider.id}/synthetic-primary`;
    await session.save({
      provider_model_cache: cache, custom_providers: [provider], advanced_model_ui: true,
      transcription_default_model: primary, transcription_fallback_models: [], cleanup_default_model: primary, cleanup_fallback_models: [],
    });
    await page.reload();
    await openModels(page, { phone: true });
    const trigger = page.getByRole('button', { name: 'Change model', exact: true }).nth(index);
    await trigger.waitFor();
    const dialog = page.getByRole('dialog');
    async function openPromptly() {
      const opening = await trigger.evaluate(button => new Promise(resolve => {
        const start = performance.now();
        button.click();
        let hiddenRows;
        const frame = () => {
          const card = document.querySelector('.picker-card');
          if (card && hiddenRows === undefined) {
            hiddenRows = [...card.querySelectorAll('.model-row')].filter(row => Number(getComputedStyle(row).opacity) < 1).length;
          }
          if (card && Number(getComputedStyle(card).opacity) >= 0.9) {
            requestAnimationFrame(() => resolve({ elapsed: performance.now() - start, hiddenRows }));
          } else requestAnimationFrame(frame);
        };
        requestAnimationFrame(frame);
      }));
      expect(opening.hiddenRows).toBe(0);
      test.info().annotations.push({ type: 'click-to-visible-ms', description: String(opening.elapsed) });
      await expect(dialog.getByRole('searchbox', { name: 'Search models' })).toBeEnabled();
    }
    await openPromptly();
    const current = dialog.locator('.row-main[aria-current="true"]');
    await expect(current).toContainText('synthetic-primary');
    expect(await dialog.locator('.model-row').count()).toBeLessThan(160);
    const rail = dialog.getByRole('navigation', { name: 'Filter by provider' });
    await rail.getByRole('button', { name: /OpenRouter/ }).click();
    await page.route('**/__verenu_dev/invoke', async route => {
      if (route.request().postDataJSON()?.command !== 'get_provider_model_catalog') return route.fallback();
      requests++;
      await new Promise(resolve => { release = resolve; page.heldCommands.push(resolve); });
      await route.abort('connectionfailed');
    });
    await dialog.getByRole('button', { name: 'Refresh models', exact: true }).click();
    await expect.poll(() => requests).toBe(1);
    await phoneBack(page);
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await dialog.waitFor({ state: 'detached' });
    await openPromptly();
    // On a phone the picker opens at the provider in use, which is not the one being refreshed.
    await rail.getByRole('button', { name: 'All', exact: true }).click();
    await expect(dialog.getByRole('status')).toContainText('You can still choose a model');
    const search = dialog.getByRole('searchbox', { name: 'Search models' });
    await search.fill('synthetic/model-499');
    await expect(dialog.locator('.model-row')).toHaveCount(1);
    await expect(dialog.getByText('synthetic/model-499', { exact: true }).first()).toBeVisible();
    await search.fill('');
    await page.screenshot({ path: test.info().outputPath(`${task}-refresh-pending.png`) });
    release();
    await expect(dialog.getByRole('status')).toContainText('Refresh unavailable');
    await expect.poll(async () => (await session.setting('provider_model_cache')).openrouter.lastError).not.toBeNull();
    const failedAttempt = (await session.setting('provider_model_cache')).openrouter.lastAttemptAt;
    expect(await dialog.locator('.model-row').count()).toBeLessThan(160);
    await search.fill('synthetic/model-499');
    await expect(dialog.locator('.model-row')).toHaveCount(1);
    await expect(dialog.getByText('synthetic/model-499', { exact: true }).first()).toBeVisible();
    await search.fill('');
    await rail.getByRole('button', { name: /OpenRouter/ }).click();
    await dialog.getByRole('button', { name: 'Refresh models', exact: true }).click();
    await expect.poll(() => requests).toBe(2);
    const shown = await dialog.locator('.model-row').count();
    await dialog.getByRole('button', { name: /Show next .* OpenRouter models/ }).click();
    expect(await dialog.locator('.model-row').count()).toBeGreaterThan(shown);
    await rail.getByRole('button', { name: /Synthetic picker endpoint/ }).click();
    await expect(dialog.getByRole('status')).not.toContainText('Refreshing');
    await dialog.locator('.row-main').filter({ hasText: 'synthetic-alternative' }).click();
    await expect(dialog).toHaveCount(0);
    await expect.poll(() => session.setting(`${task}_default_model`)).toBe(`${provider.id}/synthetic-alternative`);
    release();
    await expect.poll(async () => (await session.setting('provider_model_cache')).openrouter.lastAttemptAt).toBeGreaterThan(failedAttempt);
    expect(await session.setting(`${task}_default_model`)).toBe(`${provider.id}/synthetic-alternative`);

    await page.reload();
    await openModels(page, { phone: true });
    await expect(page.locator(`[data-setting-target="models-${task}"]`)).toContainText('synthetic-alternative');
    await trigger.click();
    await expect(current).toContainText('synthetic-alternative');
    await phoneBack(page);
    await expect(dialog).toHaveCount(0);
    await page.locator(`[data-setting-target="models-${task}"]`).getByRole('button', { name: /Add backup/ }).click();
    await rail.getByRole('button', { name: /Synthetic picker endpoint/ }).click();
    await dialog.locator('.row-main').filter({ hasText: 'synthetic-primary' }).click();
    await expect.poll(() => session.setting(`${task}_fallback_models`)).toContain(primary);
    expect(await session.setting(`${task}_default_model`)).toBe(`${provider.id}/synthetic-alternative`);
  });
}
