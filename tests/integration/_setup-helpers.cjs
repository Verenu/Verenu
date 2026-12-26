'use strict';

const { expect } = require('playwright/test');
const { TARGET_URL, seedDevState } = require('./_dev-helpers.cjs');

const USER_AGENTS = {
  linux: 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) Safari/605.1.15',
  windows: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36',
  mac: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 14_6) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36',
  android: 'Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Mobile Safari/537.36',
};
const idle = { current_model_id: null, is_loaded: false, is_loading: false, is_downloading: false, downloading_model_id: null };
const downloading = (id) => ({ ...idle, is_downloading: true, downloading_model_id: id });

/** Opens first-run setup against the mock backend. Page errors are pushed to `errors`. */
async function openSetup(browser, errors, { settings = {}, os = 'linux', viewport = { width: 900, height: 600 }, motion = false, ...seed } = {}) {
  const page = await browser.newPage({ viewport, userAgent: USER_AGENTS[os], reducedMotion: motion ? 'no-preference' : 'reduce' });
  page.on('pageerror', error => errors.push(error.message));
  await page.route('**/*', route => new URL(route.request().url()).origin === new URL(TARGET_URL).origin ? route.continue() : route.abort());
  await seedDevState(page, {
    settings: { setup_complete: false, force_setup_on_launch: true, verenu_service_checks_enabled: false, ...settings },
    ...seed,
  });
  await page.goto(TARGET_URL, { waitUntil: 'networkidle' });
  return page;
}

const setup = page => page.getByTestId('setup');
const button = (page, name) => setup(page).getByRole('button', { name, exact: typeof name === 'string' });
const heading = (page, name) => setup(page).getByRole('heading', { name });

/** Clicks once the screen has settled: setup ignores clicks right after a change, so a double-click cannot answer twice. */
async function press(page, name) {
  await expect(button(page, name)).toBeEnabled();
  await page.waitForTimeout(400);
  await button(page, name).click();
}

const emit = (page, name, payload) => page.evaluate(async ([event, detail]) => {
  const { emit: send } = await import('/src/lib/tauri.ts');
  await send(event, detail);
}, [name, payload]);
const commands = page => page.evaluate(async () => {
  const { frontendIpcActivity } = await import('/src/lib/diagnostics.ts');
  return frontendIpcActivity.snapshot().map(item => item.command);
});
const savedSettings = page => page.evaluate(() => JSON.parse(localStorage.getItem('verenu:dev-settings') || '{}'));

/** Holds the default Linux and Windows shortcut for `ms`. */
async function holdShortcut(page, ms = 700) {
  await page.keyboard.down('ControlLeft');
  await page.keyboard.down('MetaLeft');
  await page.waitForTimeout(ms);
  await page.keyboard.up('MetaLeft');
  await page.keyboard.up('ControlLeft');
}

/** Runs named cases a few at a time: more pages than this starve the dev server on a busy machine. */
async function runCases(cases, errors, close) {
  const failures = [];
  const queue = Object.entries(cases);
  await Promise.all(Array.from({ length: 4 }, async () => {
    for (let next = queue.shift(); next; next = queue.shift()) {
      const [name, run] = next;
      try { await (await run())?.close(); } catch (error) { failures.push(`${name}: ${error.message}`); }
    }
  }));
  await close();
  failures.push(...errors);
  if (failures.length) { console.error(`FAIL\n${failures.join('\n\n')}`); process.exit(1); }
}

module.exports = { openSetup, setup, button, heading, press, emit, commands, savedSettings, holdShortcut, runCases, downloading };
