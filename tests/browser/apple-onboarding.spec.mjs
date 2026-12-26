import { test, expect } from './fixtures.mjs';
import path from 'node:path';

async function openResumedSetup(page, session) {
  const progressLoaded = page.waitForResponse(response => response.url().endsWith('/__verenu_dev/invoke')
    && response.request().postDataJSON()?.command === 'get_setting'
    && response.request().postDataJSON()?.args?.key === 'setup_progress');
  await page.goto(session.access.localAccessUrl);
  await progressLoaded;
}

test('Finish rechecks native Apple availability before saving setup choices', async ({ page, session }) => {
  const saved = await session.invoke('get_all_settings');
  const fresh = { state: 'intelligence-disabled', available: false, message: 'Presentation fixture: disabled after Models' };
  let refreshCalls = 0;
  let releaseRefresh;
  const refreshReleased = new Promise(resolve => { releaseRefresh = resolve; });
  let startedRefresh;
  const refreshStarted = new Promise(resolve => { startedRefresh = resolve; });
  try {
    const keyStatus = await session.invoke('get_api_key_status');
    const missingKeys = Object.fromEntries(Object.keys(keyStatus).map(provider => [provider, provider === 'local']));
    await page.route('**/__verenu_dev/invoke', async route => {
      if (route.request().postDataJSON()?.command !== 'get_api_key_status') return route.continue();
      await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(missingKeys) });
    });
    await page.goto('about:blank');
    await session.invoke('save_setting', { key: 'transcription_provider', value: 'groq' });
    await session.invoke('save_setting', { key: 'transcription_default_model', value: 'groq/whisper-large-v3-turbo' });
    await session.invoke('save_setting', { key: 'setup_complete', value: false });
    await session.invoke('save_setting', { key: 'setup_progress', value: { step: 3, provider: 'groq' } });
    await session.invoke('save_setting', { key: 'cleanup_intensity', value: 'medium' });
    await openResumedSetup(page, session);
    await page.getByRole('button', { name: "I'll add it later", exact: true }).click();
    await page.getByRole('button', { name: 'Skip anyway', exact: true }).click();
    await expect(page.getByRole('heading', { name: 'Speed or accuracy?' })).toBeVisible();
    await page.evaluate(async () => {
      const { appleIntelligence, refreshAppleIntelligence } = await import('/src/lib/appleIntelligence.svelte.ts');
      await refreshAppleIntelligence();
      appleIntelligence.status = { state: 'available', available: true, message: 'Cached presentation fixture' };
    });
    await page.getByRole('switch', { name: 'Clean up with Apple Intelligence', exact: true }).click();
    for (let step = 0; step < 5; step++) await page.getByRole('button', { name: 'Next', exact: true }).click();
    const finish = page.getByRole('button', { name: 'Finish setup', exact: true });
    await expect(finish).toBeVisible();
    await expect(page.locator('.done-step').getByRole('button', { name: 'Add API key', exact: true })).toBeVisible();
    await page.route('**/__verenu_dev/invoke', async route => {
      if (route.request().postDataJSON()?.command !== 'get_apple_intelligence_availability') return route.fallback();
      refreshCalls++;
      startedRefresh();
      await refreshReleased;
      await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(fresh) });
    });
    const directory = path.dirname(process.env.VERENU_SESSION_ACCESS_FILE);
    await page.evaluate(async () => {
      await Promise.all(document.getAnimations().filter(animation => animation.effect?.getComputedTiming().iterations !== Infinity).map(animation => animation.finished.catch(() => {})));
    });
    await page.screenshot({ path: path.join(directory, `apple-finish-before-${test.info().project.name}.png`) });
    await finish.click();
    await refreshStarted;
    await expect(page.getByRole('button', { name: 'Saving…', exact: true })).toBeDisabled();
    await expect(page.locator('.done-step').getByRole('button', { name: 'Add API key', exact: true })).toBeDisabled();
    await expect(page.getByRole('button', { name: 'Saving…', exact: true })).toBeVisible();
    releaseRefresh();
    await expect(page.getByText('Apple Intelligence cleanup is selected but is not ready on this Mac.', { exact: false }).first()).toBeVisible();
    await expect(finish).toBeEnabled();
    expect(refreshCalls).toBe(1);
    expect(await page.evaluate(async () => (await import('/src/lib/appleIntelligence.svelte.ts')).appleIntelligence.status)).toEqual(fresh);
    expect(await session.invoke('get_setting', { key: 'setup_complete' })).toBe(false);
    for (const key of ['cleanup_default_model', 'cleanup_provider']) {
      expect(await session.invoke('get_setting', { key })).toEqual(saved[key]);
    }
    expect(await session.invoke('get_setting', { key: 'transcription_default_model' })).toBe('groq/whisper-large-v3-turbo');
    expect(await session.invoke('get_setting', { key: 'transcription_provider' })).toBe('groq');
    await page.screenshot({ path: path.join(directory, `apple-finish-after-${test.info().project.name}.png`) });
    await page.getByRole('button', { name: 'Review models', exact: true }).click();
    const selected = page.getByRole('switch', { name: 'Clean up with Apple Intelligence', exact: true });
    await expect(selected).toHaveAttribute('aria-checked', 'true');
    await selected.click();
    await expect(selected).toHaveAttribute('aria-checked', 'false');
  } finally {
    releaseRefresh();
    await page.goto('about:blank');
    await session.invoke('save_setting', { key: 'transcription_provider', value: saved.transcription_provider ?? 'groq' });
    await session.invoke('save_setting', { key: 'transcription_default_model', value: saved.transcription_default_model ?? null });
    for (const key of ['cleanup_intensity', 'setup_complete', 'setup_progress']) {
      await session.invoke('save_setting', { key, value: saved[key] ?? (key === 'setup_complete' ? true : key === 'cleanup_intensity' ? 'medium' : null) });
    }
  }
});

test('onboarding uses native eligibility for the cleanup-only Apple option', async ({ page, session }) => {
  const saved = await session.invoke('get_all_settings');
  const availability = await session.invoke('get_apple_intelligence_availability');
  const supported = ['available', 'intelligence-disabled', 'model-not-ready'].includes(availability.state);
  const modelsStep = await page.evaluate(() => /Mac/i.test(navigator.userAgent) ? 5 : 4);
  try {
    await page.goto('about:blank');
    await session.invoke('save_setting', { key: 'transcription_provider', value: 'local' });
    await session.invoke('save_setting', { key: 'transcription_default_model', value: 'local/whisper-small' });
    await session.invoke('save_setting', { key: 'setup_complete', value: false });
    await session.invoke('save_setting', { key: 'setup_progress', value: { step: modelsStep, provider: 'local' } });
    await openResumedSetup(page, session);
    await expect(page.getByRole('heading', { name: 'Speed or accuracy?' })).toBeVisible();
    const choice = page.getByRole('switch', { name: 'Clean up with Apple Intelligence', exact: true });
    if (supported) {
      await expect(choice).toBeVisible();
      if (!availability.available) await expect(choice).toBeDisabled();
    } else {
      await expect(choice).toHaveCount(0);
      await expect(page.getByText('Clean up with Apple Intelligence', { exact: true })).toHaveCount(0);
    }
    expect(await session.invoke('get_setting', { key: 'transcription_default_model' })).toBe('local/whisper-small');
    expect(await session.invoke('get_setting', { key: 'cleanup_default_model' })).toEqual(saved.cleanup_default_model);
  } finally {
    await page.goto('about:blank');
    await session.invoke('save_setting', { key: 'transcription_provider', value: saved.transcription_provider ?? 'groq' });
    await session.invoke('save_setting', { key: 'transcription_default_model', value: saved.transcription_default_model ?? null });
    await session.invoke('save_setting', { key: 'setup_complete', value: saved.setup_complete ?? true });
    await session.invoke('save_setting', { key: 'setup_progress', value: saved.setup_progress ?? null });
  }
});

test('presentation fixture can clear a chosen cleanup after availability checking fails', async ({ page, session }) => {
  const saved = await session.invoke('get_all_settings');
  const modelsStep = await page.evaluate(() => /Mac/i.test(navigator.userAgent) ? 5 : 4);
  try {
    await page.goto('about:blank');
    await session.invoke('save_setting', { key: 'transcription_provider', value: 'local' });
    await session.invoke('save_setting', { key: 'transcription_default_model', value: 'local/whisper-small' });
    await session.invoke('save_setting', { key: 'setup_complete', value: false });
    await session.invoke('save_setting', { key: 'setup_progress', value: { step: modelsStep, provider: 'local' } });
    await session.invoke('save_setting', { key: 'cleanup_intensity', value: 'medium' });
    await openResumedSetup(page, session);
    await expect(page.getByRole('heading', { name: 'Speed or accuracy?' })).toBeVisible();
    const downloads = page.getByRole('button', { name: /^Download / });
    const originalDownloads = await downloads.allTextContents();
    await page.evaluate(async () => {
      const { appleIntelligence, refreshAppleIntelligence } = await import('/src/lib/appleIntelligence.svelte.ts');
      await refreshAppleIntelligence();
      appleIntelligence.status = { state: 'available', available: true, message: 'Presentation fixture' };
    });
    const choice = page.getByRole('switch', { name: 'Clean up with Apple Intelligence', exact: true });
    await choice.click();
    await expect(choice).toHaveAttribute('aria-checked', 'true');
    await page.evaluate(async () => {
      const { appleIntelligence } = await import('/src/lib/appleIntelligence.svelte.ts');
      appleIntelligence.status = { state: 'unavailable', available: false, message: 'Presentation fixture: check failed' };
    });
    await expect(choice).toHaveCount(0);
    const recovery = page.getByRole('button', { name: 'Turn off selected cleanup', exact: true });
    await expect(recovery).toBeVisible();
    await recovery.click();
    await expect(recovery).toHaveCount(0);
    expect(await downloads.allTextContents()).toEqual(originalDownloads);
    expect(await session.invoke('get_setting', { key: 'cleanup_default_model' })).toEqual(saved.cleanup_default_model);
    expect(await session.invoke('get_setting', { key: 'transcription_default_model' })).toBe('local/whisper-small');
  } finally {
    await page.goto('about:blank');
    await session.invoke('save_setting', { key: 'transcription_provider', value: saved.transcription_provider ?? 'groq' });
    await session.invoke('save_setting', { key: 'transcription_default_model', value: saved.transcription_default_model ?? null });
    await session.invoke('save_setting', { key: 'cleanup_intensity', value: saved.cleanup_intensity ?? 'medium' });
    await session.invoke('save_setting', { key: 'setup_complete', value: saved.setup_complete ?? true });
    await session.invoke('save_setting', { key: 'setup_progress', value: saved.setup_progress ?? null });
  }
});

test('presentation fixture keeps Apple cleanup inactive when onboarding cleanup is Off', async ({ page, session }) => {
  const saved = await session.invoke('get_all_settings');
  const modelsStep = await page.evaluate(() => /Mac/i.test(navigator.userAgent) ? 5 : 4);
  try {
    await page.goto('about:blank');
    await session.invoke('save_setting', { key: 'transcription_provider', value: 'local' });
    await session.invoke('save_setting', { key: 'transcription_default_model', value: 'local/whisper-small' });
    await session.invoke('save_setting', { key: 'setup_complete', value: false });
    await session.invoke('save_setting', { key: 'setup_progress', value: { step: modelsStep, provider: 'local' } });
    await session.invoke('save_setting', { key: 'cleanup_intensity', value: 'none' });
    await openResumedSetup(page, session);
    await expect(page.getByRole('heading', { name: 'Speed or accuracy?' })).toBeVisible();
    const downloads = page.getByRole('button', { name: /^Download / });
    const originalDownloads = await downloads.allTextContents();
    await page.evaluate(async () => {
      const { appleIntelligence, refreshAppleIntelligence } = await import('/src/lib/appleIntelligence.svelte.ts');
      await refreshAppleIntelligence();
      appleIntelligence.status = { state: 'available', available: true, message: 'Presentation fixture' };
    });
    const choice = page.getByRole('switch', { name: 'Clean up with Apple Intelligence', exact: true });
    await expect(choice).toBeVisible();
    await choice.click();
    await expect(choice).toHaveAttribute('aria-checked', 'true');
    await expect(page.getByText('Cleanup is off, so Apple Intelligence is not used.', { exact: false })).toBeVisible();
    expect(await downloads.allTextContents()).toEqual(originalDownloads);
    await page.evaluate(async () => {
      const { appleIntelligence } = await import('/src/lib/appleIntelligence.svelte.ts');
      appleIntelligence.status = { state: 'model-not-ready', available: false, message: 'Presentation fixture: model downloading' };
    });
    await expect(choice).toHaveAttribute('aria-checked', 'true');
    await expect(page.getByText('Selected, but not ready.', { exact: false })).toHaveCount(0);
    expect(await session.invoke('get_setting', { key: 'cleanup_default_model' })).toEqual(saved.cleanup_default_model);
    expect(await session.invoke('get_setting', { key: 'transcription_default_model' })).toBe('local/whisper-small');
  } finally {
    await page.goto('about:blank');
    await session.invoke('save_setting', { key: 'transcription_provider', value: saved.transcription_provider ?? 'groq' });
    await session.invoke('save_setting', { key: 'transcription_default_model', value: saved.transcription_default_model ?? null });
    await session.invoke('save_setting', { key: 'cleanup_intensity', value: saved.cleanup_intensity ?? 'medium' });
    await session.invoke('save_setting', { key: 'setup_complete', value: true });
    await session.invoke('save_setting', { key: 'setup_progress', value: saved.setup_progress ?? null });
  }
});
