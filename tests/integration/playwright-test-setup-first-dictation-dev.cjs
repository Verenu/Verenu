'use strict';

// A new user must never be asked to test dictation that cannot work, and must
// always have a way from here to their own words on screen.
const assert = require('node:assert/strict');
const { chromium, expect } = require('playwright/test');
const { openSetup, setup, button, heading, press, emit, commands, savedSettings, holdShortcut, runCases, downloading } = require('./_setup-helpers.cjs');

const STEP = { engine: 1, key: 2, microphone: 3, try: 4, choices: 5, typing: 6, done: 7 };
const MAIN = 'parakeet-v3';
const STARTER = 'moonshine-small';

(async () => {
  const browser = await chromium.launch({ headless: true });
  const errors = [];
  const open = (options) => openSetup(browser, errors, options);
  const at = (step, provider = 'local', more = {}) => ({ setup_progress: { version: 2, step, provider, ...more } });
  const askToTalk = page => expect(heading(page, /^Hold .* and answer/)).toBeVisible({ timeout: 10_000 });

  /** Sync as a desktop app reports it. A browser on its own has none. */
  const syncStatus = (page, more) => page.evaluate(async (status) => {
    localStorage.setItem('verenu:dev-sync-status', JSON.stringify(status));
    await (await import('/src/lib/syncStore.svelte.ts')).refreshSyncStatus();
  }, { this_device: { uuid: 'me', name: 'Studio PC', port: 48211 }, listener_active: true, pairing: null, discovered: [], peers: [], last_error_hint: null, ...more });

  const onDevice = (more = {}) => ({ settings: { ...at(STEP.choices, 'local', { downloading: [MAIN] }), ...more }, localSttModels: { [MAIN]: { downloaded: true } } });
  const cleanupRow = page => setup(page).locator('.setup-cleanup-model');

  const cases = {
    async 'AI clean-up is offered with its size, and skipping it changes nothing'() {
      const page = await open(onDevice());
      await expect(cleanupRow(page)).toContainText('Free, no key.');
      await expect(button(page, 'Download, 2.0 GB')).toBeVisible();
      await press(page, 'Continue');
      await press(page, 'Open Verenu');
      await expect(setup(page)).toHaveCount(0);
      assert(!(await commands(page)).includes('download_local_llm_model'), 'downloaded without asking');
      assert.equal((await savedSettings(page)).cleanup_intensity, 'rules');
      return page;
    },
    async 'AI clean-up can be chosen before it has arrived'() {
      const page = await open(onDevice());
      await press(page, 'Download, 2.0 GB');
      await expect(cleanupRow(page)).toContainText('Basic clean-up runs until it is here.');
      await expect(page.getByRole('radio', { name: 'Medium', exact: true })).toBeChecked();
      await expect(page.getByTestId('setup-rule')).toContainText('Cleanup: Medium.');
      await page.getByRole('radio', { name: 'Strong', exact: true }).click();
      await expect(page.getByTestId('setup-rule')).toContainText('Cleanup: Strong.');
      await expect(cleanupRow(page)).toContainText('Ready', { timeout: 10_000 });
      const saved = await savedSettings(page);
      assert.deepEqual([saved.cleanup_intensity, saved.cleanup_default_model], ['high', 'local/qwen2.5-3b-instruct']);
      return page;
    },
    async 'a failed AI clean-up download says why, and neither blocks setup nor comes back by itself'() {
      const page = await open(onDevice());
      await press(page, 'Download, 2.0 GB');
      await page.evaluate(() => localStorage.setItem('verenu:dev-local-llm-state', '{}'));
      await emit(page, 'local-llm-model-download-failed', { model_id: 'qwen2.5-3b-instruct', error: 'no space left on device' });
      await expect(page.getByTestId('cleanup-failed')).toBeVisible();
      await expect(button(page, 'Continue')).toBeEnabled();
      await page.waitForTimeout(600);
      assert.equal((await commands(page)).filter(command => command === 'download_local_llm_model').length, 1);
      await press(page, 'Try again');
      await expect(cleanupRow(page)).toContainText('Ready', { timeout: 10_000 });
      return page;
    },
    async 'a cancelled AI clean-up download goes back to the offer'() {
      const page = await open(onDevice());
      await press(page, 'Download, 2.0 GB');
      await press(page, 'Cancel the AI clean-up download');
      await expect(button(page, /^Download, [12]\.\d GB$/)).toBeVisible();
      await expect.poll(async () => (await savedSettings(page)).cleanup_intensity).toBe('rules');
      return page;
    },
    async 'a computer with too little memory is told so, and can use a service'() {
      const page = await open(onDevice({ __hardware: { total_ram_mb: 3600, free_ram_mb: 900, gpus: [] } }));
      await expect(cleanupRow(page)).toContainText('too little memory');
      await press(page, 'Use a cloud service');
      await expect(page.locator('.settings-page').getByRole('heading', { name: 'Models & providers', exact: true })).toBeVisible();
      return page;
    },
    async 'all six services are there, and a pasted key finds its own'() {
      const page = await open({ settings: at(STEP.key, 'groq') });
      await expect(page.getByRole('radio')).toHaveCount(3);
      await press(page, 'AssemblyAI, xAI, OpenRouter');
      await expect(page.getByRole('radio')).toHaveCount(6);
      await page.getByLabel('Groq API key').fill('xai-dev-session-placeholder');
      await expect(page.getByRole('radio', { name: /xAI/ })).toBeChecked();
      await press(page, 'Use this key');
      await askToTalk(page);
      assert.equal((await savedSettings(page)).transcription_default_model, 'xai/grok-voice-transcribe-2.0');
      return page;
    },
    async 'the last screen points to what else a computer can do'() {
      const page = await open({ settings: { __provider_connected: { groq: true }, ...at(STEP.choices, 'groq') } });
      await press(page, 'Continue');
      const extras = page.getByTestId('setup-extras');
      await expect(extras).toContainText('End with "okay, send it" and Verenu presses Enter once it sees your text arrive.');
      await press(page, 'Turn it on');
      await expect(extras).toContainText('It is on.');
      assert.equal((await savedSettings(page)).send_phrase_enabled, true);
      await press(page, 'Integrations');
      await expect(page.locator('.settings-page').getByRole('heading', { name: 'Integrations', exact: true })).toBeVisible();
      return page;
    },
    async 'Home stays hidden while setup is still loading'() {
      const page = await open();
      let release;
      const held = new Promise(done => { release = done; });
      await page.route(/views\/Setup\.svelte/, async route => { await held; await route.continue(); });
      await page.reload({ waitUntil: 'domcontentloaded' });
      await expect(page.locator('.deferred-loading')).toBeAttached({ timeout: 15_000 });
      await expect(page.locator('.body')).toBeHidden();
      release();
      await expect(setup(page)).toBeVisible();
      return page;
    },
    async 'the free path goes from nothing to written words'() {
      const page = await open();
      await press(page, 'Get started');
      await expect(button(page, /^Download, 99 MB$/)).toBeVisible();
      assert(!(await commands(page)).some(command => /^download_/.test(command)), 'downloaded before the choice');
      await press(page, /^Download, 99 MB$/);
      await askToTalk(page);
      const saved = await savedSettings(page);
      assert.equal(saved.transcription_default_model, `local/${MAIN}`);
      assert.deepEqual(saved.transcription_fallback_models, [`local/${STARTER}`]);
      assert.notEqual(saved.setup_complete, true);
      await page.keyboard.down('ControlLeft');
      await expect(heading(page, 'Good. Now Super too.')).toBeVisible();
      await page.keyboard.down('MetaLeft');
      await expect(heading(page, 'Listening.')).toBeVisible();
      await page.waitForTimeout(900);
      await page.keyboard.up('MetaLeft');
      await page.keyboard.up('ControlLeft');
      await expect(heading(page, 'Writing it down.')).toBeVisible();
      await emit(page, 'verenu:transcribed', 'Order without me.');
      await expect(page.getByTestId('setup-success')).toBeVisible();
      await expect(page.getByTestId('setup-words')).toContainText('Order without me.');
      await press(page, 'Continue');
      await expect(heading(page, 'Make it yours.')).toBeVisible();
      await press(page, 'Continue');
      await press(page, 'Open Verenu');
      await expect(setup(page)).toHaveCount(0);
      assert.equal((await savedSettings(page)).setup_complete, true);
      return page;
    },
    async 'a lone quick tap explains how to hold, a double-tap does not'() {
      const page = await open({ settings: { __provider_connected: { groq: true }, ...at(STEP.try, 'groq') } });
      await askToTalk(page);
      const hint = heading(page, 'Hold it a little longer.');
      await holdShortcut(page, 60);
      await holdShortcut(page, 60);
      await page.waitForTimeout(700);
      await expect(hint).toHaveCount(0);
      await holdShortcut(page, 60);
      await expect(hint).toBeVisible();
      return page;
    },
    async 'people can practice while the model downloads, and nothing is transcribed'() {
      const page = await open({ settings: at(STEP.try, 'local', { downloading: [STARTER, MAIN] }), localSttState: downloading(STARTER) });
      await emit(page, 'local-stt-model-download-progress', { model_id: STARTER, downloaded_bytes: 42, total_bytes: 100, progress: 0.42 });
      await expect(heading(page, 'Practice while it downloads.')).toBeVisible();
      await expect(page.getByRole('progressbar', { name: 'Speech model download' })).toHaveAttribute('aria-valuenow', /^4\d$/);
      await holdShortcut(page);
      await expect(heading(page, 'You have got it.')).toBeVisible();
      const ran = await commands(page);
      assert(ran.includes('discard_setup_try_recording'), 'practice audio was not thrown away');
      assert(!ran.includes('stop_setup_try_recording'), 'practice asked for a transcription');
      return page;
    },
    async 'leaving without a key or a model says dictation will not work and offers both'() {
      const page = await open();
      await press(page, 'Get started');
      await press(page, 'Use an API key');
      await holdShortcut(page);
      await press(page, 'Finish later');
      await expect(page.getByTestId('setup-missing')).toContainText('API key');
      await expect(heading(page, "Verenu can't write yet.")).toBeVisible();
      assert(!(await commands(page)).includes('start_setup_try_recording'), 'recorded without a speech engine');
      await press(page, 'Add a key');
      await press(page, /^Download the free speech model, 99 MB$/);
      await askToTalk(page);
      return page;
    },
    async 'opening Verenu anyway stays possible'() {
      const page = await open({ settings: { setup_progress: { version: 2, step: STEP.engine } } });
      await press(page, 'Finish later');
      await press(page, 'Open Verenu anyway');
      await expect(setup(page)).toHaveCount(0);
      const saved = await savedSettings(page);
      assert.equal(saved.setup_complete, true);
      assert.equal(saved.transcription_default_model ?? null, null);
      return page;
    },
    async 'the test runs on the provider chosen in setup'() {
      const page = await open({ settings: at(STEP.engine) });
      await press(page, 'Use an API key');
      await page.waitForTimeout(400);
      await page.getByRole('radio', { name: /OpenAI/ }).check();
      await page.getByLabel('OpenAI API key').fill('dev-session-placeholder');
      await press(page, 'Use this key');
      await askToTalk(page);
      assert.match((await savedSettings(page)).transcription_default_model, /^openai\//);
      return page;
    },
    async 'a refused key never reaches the test'() {
      const page = await open({ settings: { __key_validation: { status: 'invalid' }, ...at(STEP.key, 'groq') } });
      await page.getByLabel('Groq API key').fill('dev-session-placeholder');
      await press(page, 'Use this key');
      await expect(setup(page).getByRole('alert')).toContainText("Groq didn't accept that key");
      await expect(heading(page, 'Paste your key.')).toBeVisible();
      await press(page, 'Finish later');
      await expect(page.getByTestId('setup-missing')).toContainText('refused');
      return page;
    },
    async 'a late key check does not block a provider chosen since'() {
      const page = await open({ settings: { __key_validation: { status: 'invalid', delayMs: 1500 }, ...at(STEP.key, 'groq') } });
      await page.getByLabel('Groq API key').fill('dev-session-placeholder');
      await press(page, 'Use this key');
      await press(page, 'Back');
      await press(page, /^Download, 99 MB$/);
      await page.waitForTimeout(1500);
      await askToTalk(page);
      return page;
    },
    async 'an on-device model that cannot understand the language is not offered as ready'() {
      const page = await open({
        settings: { ...at(STEP.try), transcription_provider: 'local', transcription_default_model: `local/${MAIN}`, transcription_language: 'ja' },
        localSttModels: { [MAIN]: { downloaded: true } },
      });
      await expect(heading(page, 'Verenu needs a speech model.')).toBeVisible();
      await holdShortcut(page);
      assert(!(await commands(page)).includes('start_setup_try_recording'), 'recorded with a model that cannot understand the language');
      return page;
    },
    async 'a tap that is too short says to hold the keys, and is not transcribed'() {
      const page = await open({ settings: { __provider_connected: { groq: true }, ...at(STEP.try, 'groq') } });
      await askToTalk(page);
      await holdShortcut(page, 60);
      await expect(heading(page, 'Hold it a little longer.')).toBeVisible();
      const ran = await commands(page);
      assert(ran.includes('discard_setup_try_recording') && !ran.includes('stop_setup_try_recording'));
      return page;
    },
    async 'releasing the keys before the microphone opens still stops it'() {
      const page = await open({ settings: { __provider_connected: { groq: true }, ...at(STEP.try, 'groq') } });
      await askToTalk(page);
      await page.evaluate(() => {
        for (const [type, code] of [['keydown', 'ControlLeft'], ['keydown', 'MetaLeft'], ['keyup', 'MetaLeft'], ['keyup', 'ControlLeft']]) {
          window.dispatchEvent(new KeyboardEvent(type, { code, bubbles: true, cancelable: true }));
        }
      });
      await expect.poll(async () => (await commands(page)).includes('discard_setup_try_recording')).toBe(true);
      return page;
    },
    async 'hearing nothing explains itself and can be tried again right away'() {
      const page = await open({ settings: { __provider_connected: { groq: true }, ...at(STEP.try, 'groq') } });
      await askToTalk(page);
      await holdShortcut(page);
      await emit(page, 'verenu:error', 'No speech detected');
      await expect(page.getByTestId('setup-try-error')).toContainText('talk a little louder');
      await holdShortcut(page);
      await emit(page, 'verenu:transcribed', 'Second time lucky.');
      await expect(page.getByTestId('setup-success')).toBeVisible();
      return page;
    },
    async 'a breath or a filler word does not leave the test waiting'() {
      const page = await open({ settings: { __provider_connected: { groq: true }, ...at(STEP.try, 'groq') } });
      await askToTalk(page);
      await holdShortcut(page);
      await expect(heading(page, 'Writing it down.')).toBeVisible();
      await emit(page, 'verenu:setup-try-ended', null);
      await expect(heading(page, "I didn't catch any words.")).toBeVisible();
      await holdShortcut(page);
      await emit(page, 'verenu:transcribed', 'Second time lucky.');
      await emit(page, 'verenu:setup-try-ended', null);
      await expect(page.getByTestId('setup-success')).toBeVisible();
      return page;
    },
    async 'the drawn keys work without a keyboard shortcut'() {
      const page = await open({ settings: { __provider_connected: { groq: true }, ...at(STEP.try, 'groq') } });
      await askToTalk(page);
      const keys = page.getByTestId('hold-to-talk');
      await keys.hover();
      await page.mouse.down();
      await expect(heading(page, 'Listening.')).toBeVisible();
      await page.waitForTimeout(900);
      await page.mouse.up();
      await expect(heading(page, 'Writing it down.')).toBeVisible();
      return page;
    },
    async 'a failed download says why and can be retried'() {
      const page = await open({ settings: at(STEP.try, 'local', { downloading: [STARTER, MAIN] }), localSttState: downloading(STARTER) });
      await expect(heading(page, 'Practice while it downloads.')).toBeVisible();
      await page.evaluate(() => localStorage.setItem('verenu:dev-local-stt-state', JSON.stringify({ is_downloading: false, downloading_model_id: null })));
      await emit(page, 'local-stt-model-download-failed', { model_id: STARTER, error: 'error sending request: connection refused' });
      await expect(page.getByTestId('setup-download-failed')).toBeVisible();
      await press(page, 'Try again');
      await askToTalk(page);
      return page;
    },
    async 'someone who quit after their first words is not tested again'() {
      const page = await open({ settings: { __provider_connected: { groq: true }, ...at(STEP.try, 'groq') } });
      await askToTalk(page);
      await holdShortcut(page);
      await emit(page, 'verenu:transcribed', 'Hello.');
      await expect(page.getByTestId('setup-success')).toBeVisible();
      await expect.poll(async () => (await savedSettings(page)).setup_progress?.step).toBe(STEP.choices);
      return page;
    },
    async 'a desktop without the shortcut gets a button to hold, and is told what is missing'() {
      const page = await open({ settings: { __provider_connected: { groq: true }, ...at(STEP.try, 'groq') } });
      await askToTalk(page);
      await emit(page, 'verenu:shortcuts-changed', [{ id: 'dictation', requested: 'Ctrl+Super', active: null, codes: [], note: 'No available shortcut.', conflict: null }]);
      await expect(heading(page, 'Hold the button and answer.')).toBeVisible();
      const talk = page.getByTestId('hold-to-talk');
      await expect(talk).toHaveText('Hold to talk');
      await page.waitForTimeout(400);
      await talk.dispatchEvent('pointerdown', { button: 0, pointerId: 1 });
      await expect(heading(page, 'Listening.')).toBeVisible();
      await page.waitForTimeout(900);
      await talk.dispatchEvent('pointerup', { button: 0, pointerId: 1 });
      await emit(page, 'verenu:transcribed', 'Held with the mouse.');
      await expect(page.getByTestId('setup-success')).toContainText('Next, how you want it written');
      await press(page, 'Continue');
      await expect(heading(page, 'Make it yours.')).toBeVisible();
      await press(page, 'Continue');
      await expect(page.getByTestId('setup-missing')).toContainText('Shortcut');
      await expect(heading(page, 'One thing left: the shortcut.')).toBeVisible();
      await expect(button(page, 'Set it up')).toBeVisible();
      return page;
    },
    async 'the first choices show their effect and are saved, theme and all'() {
      const page = await open({ settings: { __provider_connected: { groq: true }, ...at(STEP.choices, 'groq'), transcription_provider: 'groq', transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b' } });
      const choose = (group, name) => page.getByTestId('setup-choices').getByRole('radiogroup', { name: group }).getByRole('radio', { name, exact: true }).click();
      await expect(heading(page, 'Make it yours.')).toBeVisible();
      await page.waitForTimeout(400); // setup ignores a click right after a screen change
      await choose('Writing', 'Strong');
      await expect(page.getByTestId('setup-sample')).toHaveText('We should ship it tomorrow.');
      await choose('Tone', 'Very casual');
      await expect(page.getByTestId('setup-sample')).toHaveText('we should ship it tomorrow');
      await choose('You listen with', 'Speakers');
      await choose('Theme', 'Dark');
      await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
      await press(page, 'Continue');
      await press(page, 'Open Verenu');
      await expect(setup(page)).toHaveCount(0);
      const saved = await savedSettings(page);
      assert.deepEqual([saved.cleanup_intensity, saved.default_tone, saved.mute_audio, saved.appearance_mode, saved.setup_complete], ['high', 'very_casual', true, 'dark', true]);
      return page;
    },
    async 'a change made in Settings during setup is kept'() {
      const page = await open({ settings: { __provider_connected: { groq: true }, ...at(STEP.choices, 'groq'), transcription_provider: 'groq', transcription_default_model: 'groq/whisper-large-v3-turbo' } });
      await press(page, 'Change the speech model');
      await expect(setup(page)).toBeHidden();
      await page.evaluate(async () => { const { invoke } = await import('/src/lib/tauri.ts'); await invoke('save_setting', { key: 'transcription_default_model', value: 'groq/whisper-large-v3' }); });
      await page.keyboard.press('Escape');
      await expect(heading(page, 'Make it yours.')).toBeVisible();
      await press(page, 'Continue');
      await press(page, 'Open Verenu');
      await expect(setup(page)).toHaveCount(0);
      assert.equal((await savedSettings(page)).transcription_default_model, 'groq/whisper-large-v3');
      return page;
    },
    async 'one device is one click past the devices step'() {
      const page = await open({ settings: { __provider_connected: { groq: true }, ...at(STEP.choices, 'groq') } });
      await syncStatus(page, {});
      await press(page, 'Continue');
      await expect(heading(page, 'Talk on one. The others go quiet.')).toBeVisible();
      await press(page, 'Just this one');
      await expect(page.getByTestId('setup-ready')).toBeVisible();
      await press(page, 'Open Verenu');
      await expect(setup(page)).toHaveCount(0);
      assert.equal((await savedSettings(page)).setup_complete, true);
      return page;
    },
    async 'choices that were not saved yet are saved before pairing'() {
      const page = await open({ settings: { __provider_connected: { groq: true }, ...at(STEP.choices, 'groq') } });
      await expect.poll(async () => (await savedSettings(page)).mute_audio).toBe(false);
      // Without a working speech model nothing is saved on the way.
      await page.evaluate(async () => { await (await import('/src/lib/tauri.ts')).invoke('save_setting', { key: '__provider_connected', value: {} }); window.dispatchEvent(new Event('verenu:api-key-deleted')); });
      await page.waitForTimeout(300);
      await page.getByTestId('setup-choices').getByRole('radio', { name: 'Speakers', exact: true }).click();
      await syncStatus(page, {});
      await press(page, 'Continue');
      await press(page, 'Add a device');
      assert.equal((await savedSettings(page)).mute_audio, false);
      await syncStatus(page, { pairing: { kind: 'outgoing', phase: 'waiting_for_code', peer_uuid: 'p', peer_name: 'Pixel Fold', code: '481920', error: null } });
      await expect(heading(page, 'Type this on Pixel Fold.')).toBeVisible();
      await expect.poll(async () => (await savedSettings(page)).mute_audio).toBe(true);
      return page;
    },
    async 'another device is paired without leaving setup'() {
      const near = { uuid: 'p', name: 'Pixel Fold', addresses: [], port: 1, paired: false, last_seen_ms: 0 };
      const page = await open({ settings: { __provider_connected: { groq: true }, ...at(STEP.choices, 'groq') } });
      await syncStatus(page, {});
      await press(page, 'Continue');
      await press(page, 'Add a device');
      await press(page, 'It has no Verenu yet');
      await expect(setup(page).getByRole('img', { name: /QR code/ })).toBeVisible();
      await syncStatus(page, { discovered: [near] });
      await expect(heading(page, 'Found your phone.')).toBeVisible();
      await syncStatus(page, { discovered: [near], pairing: { kind: 'incoming', phase: 'awaiting_code', peer_uuid: 'p', peer_name: 'Pixel Fold', code: null, error: null } });
      await expect(heading(page, 'Type the code from Pixel Fold.')).toBeVisible();
      await expect(page.getByRole('dialog')).toHaveCount(0);
      await expect(page.locator('#add-code')).toBeFocused();
      await page.keyboard.type('481920');
      await expect(button(page, 'Pair')).toBeEnabled();
      await syncStatus(page, { peers: [{ uuid: 'p', name: 'Pixel Fold', added_at: null, last_sync_at: null, state: 'synced', error: null, online: true }] });
      await emit(page, 'verenu:sync-pair-result', { uuid: 'p', ok: true, message: '', name: 'Pixel Fold', new: true, muting: true });
      await expect(heading(page, 'Paired with Pixel Fold.')).toBeVisible();
      // The computer that was set up before sends its settings, and setup keeps them.
      await page.evaluate(async () => { const { invoke } = await import('/src/lib/tauri.ts'); await invoke('save_setting', { key: 'default_tone', value: 'formal' }); });
      await emit(page, 'verenu:sync-data-changed', { tables: ['settings'] });
      await page.waitForTimeout(300);
      await press(page, 'Continue');
      await press(page, 'Open Verenu');
      await expect(setup(page)).toHaveCount(0);
      await expect(page.getByRole('dialog')).toHaveCount(0);
      assert.equal((await savedSettings(page)).default_tone, 'formal');
      return page;
    },
    async 'the logo ends up in the sidebar'() {
      const page = await open({ motion: true, settings: { __provider_connected: { groq: true }, ...at(STEP.choices, 'groq') } });
      await press(page, 'Continue');
      await press(page, 'Open Verenu');
      await expect(setup(page)).toHaveCount(0);
      await expect(page.locator('.rail .brand svg')).toHaveCSS('opacity', '1');
      return page;
    },
    async 'a slow double-click on Get started does not answer the terms'() {
      const page = await open({ consent: 'unanswered' });
      await expect(button(page, 'Get started')).toBeVisible({ timeout: 15_000 });
      await page.waitForTimeout(400);
      const accept = button(page, 'Accept');
      // Timed in the page: on a busy machine the way there and back takes longer than a double-click.
      const second = page.evaluate(async () => {
        const find = () => [...document.querySelectorAll('[data-testid="setup"] button')].find(node => node.textContent.trim() === 'Accept');
        while (!find()) await new Promise(requestAnimationFrame);
        await new Promise(resolve => setTimeout(resolve, 400));
        find().dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 2 }));
      });
      await button(page, 'Get started').click();
      await second;
      await page.waitForTimeout(150);
      await expect(accept).toBeEnabled();
      await expect(heading(page, 'First, the small print.')).toBeVisible();
      return page;
    },
    async 'the same steps work on Windows by keyboard alone'() {
      const page = await open({ os: 'windows' });
      await expect(button(page, 'Get started')).toBeVisible({ timeout: 15_000 });
      await page.waitForTimeout(400);
      await page.keyboard.press('Enter');
      await expect(heading(page, 'Verenu needs a speech model.')).toBeVisible();
      await page.waitForTimeout(400);
      await page.keyboard.press('Tab');
      await expect(button(page, 'Use an API key')).toBeFocused();
      await page.keyboard.press('Tab');
      await page.keyboard.press('Enter');
      await askToTalk(page);
      await holdShortcut(page);
      await emit(page, 'verenu:transcribed', 'No mouse needed.');
      await expect(page.getByTestId('setup-success')).toBeVisible();
      await page.waitForTimeout(400);
      await page.keyboard.press('Enter');
      await expect(heading(page, 'Make it yours.')).toBeVisible();
      await page.waitForTimeout(400);
      await page.keyboard.press('Enter');
      await expect(page.getByTestId('setup-ready')).toBeVisible();
      await page.waitForTimeout(400);
      await page.keyboard.press('Enter');
      await expect(setup(page)).toHaveCount(0);
      return page;
    },
    async 'typing finds a language, and its menu stays below the logo'() {
      const page = await open({ settings: { setup_progress: { version: 2, step: STEP.engine } } });
      const language = button(page, 'Language you speak');
      await language.focus();
      await page.keyboard.type('gr');
      const list = setup(page).getByRole('listbox', { name: 'Language you speak' });
      await expect(list.getByRole('option', { name: 'Greek' })).toBeFocused();
      const cut = await list.evaluate((menu) => menu.getBoundingClientRect().top < menu.closest('section').getBoundingClientRect().top);
      assert(!cut, 'the menu is cut off by the logo above it');
      await page.keyboard.press('Enter');
      await expect(language).toHaveText('Greek');
      return page;
    },
    async 'the voice moves the bars'() {
      const page = await open({ motion: true, settings: { __provider_connected: { groq: true }, ...at(STEP.try, 'groq') } });
      await askToTalk(page);
      await page.getByTestId('hold-to-talk').hover();
      await page.mouse.down();
      await expect(heading(page, 'Listening.')).toBeVisible();
      const tallest = () => page.evaluate(() => Math.max(...[...document.querySelectorAll('.bars .ink')].map((ink) => {
        const box = ink.parentElement.getBoundingClientRect();
        return box.bottom - Math.max(box.top, ink.getBoundingClientRect().top);
      })));
      await page.waitForTimeout(900);
      const quiet = await tallest();
      for (let i = 0; i < 10; i++) { await emit(page, 'audio-level', 0.9); await page.waitForTimeout(50); }
      const loud = await tallest();
      await page.mouse.up();
      assert(loud > quiet * 2, `the bars did not follow the voice: ${quiet} then ${loud}`);
      return page;
    },
    async 'the keyboard alone also reaches the key field'() {
      const page = await open({ settings: { setup_progress: { version: 2, step: STEP.engine } } });
      await button(page, 'Use an API key').focus();
      await page.waitForTimeout(400);
      await page.keyboard.press('Enter');
      await expect(page.getByLabel('Groq API key')).toBeFocused();
      return page;
    },
    async 'another language never picks a cloud service or a download by itself'() {
      // Phones have the fewest speech models: none knows Swahili, and Japanese needs its own.
      const page = await open({ os: 'android', viewport: { width: 390, height: 844 }, settings: { __android_permissions: { microphone: 'granted' } } });
      const speak = async (language) => {
        await press(page, 'Language you speak');
        await page.getByRole('option', { name: language, exact: true }).click();
        await expect(button(page, 'Language you speak')).toHaveText(language);
      };
      const installed = () => page.evaluate(() => Object.keys(JSON.parse(localStorage.getItem('verenu:dev-local-stt-models') || '{}')).sort());
      await press(page, 'Get started');
      await speak('Swahili');
      await expect(heading(page, 'Swahili needs a cloud service.')).toBeVisible();
      await speak('English');
      await press(page, /^Download, 31 MB$/);
      await press(page, 'Speak');
      await page.waitForTimeout(900);
      await button(page, 'Stop').click();
      await emit(page, 'verenu:transcribed', 'From a phone.');
      await press(page, 'Continue');
      await expect(heading(page, 'Make it yours.')).toBeVisible();
      assert.deepEqual(await installed(), ['moonshine-tiny']);

      await speak('Swahili');
      await expect(page.getByTestId('language-blocked')).toContainText('understands Swahili');
      await expect(button(page, 'Continue')).toBeDisabled();
      assert.equal((await savedSettings(page)).transcription_default_model, 'local/moonshine-tiny');

      await speak('Japanese');
      await expect(page.getByTestId('language-download')).toContainText('Japanese needs another speech model.');
      await expect(button(page, 'Continue')).toBeDisabled();
      await page.waitForTimeout(500);
      assert.deepEqual(await installed(), ['moonshine-tiny'], 'downloaded a model for the new language without asking');
      await page.getByTestId('language-download').getByRole('button', { name: /^Download, \d+ MB$/ }).click();
      await expect.poll(async () => (await savedSettings(page)).transcription_default_model).toBe('local/sense-voice');
      assert.deepEqual(await installed(), ['moonshine-tiny', 'sense-voice']);
      await press(page, 'Continue');
      await press(page, 'Open Verenu');
      await expect(setup(page)).toHaveCount(0);
      return page;
    },
    async 'a phone asks for the microphone, then the test, then the button above the keyboard'() {
      const page = await open({
        os: 'android', viewport: { width: 390, height: 780 },
        settings: { __android_permissions: { microphone: 'denied', accessibility_service: 'denied', battery_exemption: 'denied', notifications: 'denied' } },
      });
      await press(page, 'Get started');
      await press(page, /^Download, 31 MB$/);
      await expect(heading(page, 'Let Verenu hear you.')).toBeVisible();
      await press(page, 'Allow microphone');
      await expect(heading(page, 'Tap Speak and answer.')).toBeVisible({ timeout: 10_000 });
      await press(page, 'Speak');
      await page.waitForTimeout(900);
      await button(page, 'Stop').click();
      await emit(page, 'verenu:transcribed', 'From a phone.');
      await press(page, 'Continue');
      await expect(heading(page, 'Make it yours.')).toBeVisible();
      await expect(setup(page).getByText('You listen with')).toHaveCount(0);
      await press(page, 'Continue');
      await expect(heading(page, 'Now let it type for you.')).toBeVisible();
      await press(page, 'Open settings');
      await expect(heading(page, 'It can type for you now.')).toBeVisible();
      await press(page, 'Continue');
      await expect(page.getByTestId('setup-ready')).toBeVisible();
      await expect(page.getByTestId('setup-extras')).toHaveCount(0);
      return page;
    },
  };

  await runCases(cases, errors, () => browser.close());
  console.log(`PASS - ${Object.keys(cases).length} first-dictation setup cases`);
})();
