import { randomUUID } from 'node:crypto';

export async function runNativePhase(label, action) {
  try { return await action(); }
  catch (error) {
    const wrapped = new Error(`${label}: ${error instanceof Error ? error.message : 'operation failed'}`, { cause: error });
    if (error?.verificationIncomplete) wrapped.verificationIncomplete = true;
    throw wrapped;
  }
}

export async function waitUntil(check, label, timeout = 30000, failOnError = false, sleep = ms => new Promise(resolve => setTimeout(resolve, ms))) {
  const deadline = Date.now() + timeout;
  let lastError;
  while (Date.now() < deadline) {
    try { if (await check()) return; }
    catch (error) { if (failOnError) throw error; lastError = error.message; }
    await sleep(200);
  }
  throw new Error(`${label} did not recover${lastError ? `: ${lastError}` : ''}`);
}

export async function markCurrentNativePage(browser) {
  const marker = `__verenu_native_page_${randomUUID().replaceAll('-', '')}`;
  const installed = await browser.execute(`window[${JSON.stringify(marker)}] = true; return window[${JSON.stringify(marker)}];`);
  if (installed !== true) throw new Error('Could not mark the current native WebView document');
  return marker;
}

export function nativePageIsReady(snapshot, navigationMarker) {
  return snapshot?.readyState === 'complete'
    && snapshot.app === true
    && snapshot.bridge === true
    && (!navigationMarker || snapshot.markerPresent !== true);
}

// `lostProbeMs` is for platforms that give no signal when a reload has finished. WebKit can
// drop the reply to a script sent while the old document closes, so a probe without an
// answer is sent again. The page still has to become ready before `deadlineMs`.
export async function waitForNativePage(browser, {
  navigationMarker,
  deadlineMs = 30_000,
  pollMs = 100,
  lostProbeMs,
  sleep = ms => new Promise(resolve => setTimeout(resolve, ms)),
} = {}) {
  const deadline = Date.now() + deadlineMs;
  const markerProbe = navigationMarker
    ? `markerPresent: window[${JSON.stringify(navigationMarker)}] === true,`
    : '';
  while (Date.now() < deadline) {
    let snapshot;
    try {
      snapshot = await browser.execute(`return {
        readyState: document.readyState,
        app: !!document.querySelector('.app'),
        bridge: !!window.__TAURI_INTERNALS__ && typeof window.__TAURI__?.core?.invoke === 'function',
        ${markerProbe}
      };`, lostProbeMs);
    } catch (error) {
      if (!lostProbeMs || error.name !== 'TimeoutError') throw error;
      continue;
    }
    if (nativePageIsReady(snapshot, navigationMarker)) return snapshot;
    await sleep(pollMs);
  }
  throw new Error(navigationMarker
    ? 'Native WebView did not finish navigation with its Tauri bridge ready'
    : 'Native WebView did not render .app with its Tauri bridge ready');
}
