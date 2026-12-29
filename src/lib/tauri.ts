import { invoke as tauriInvoke } from '@tauri-apps/api/core';
import { emit as tauriEmit, listen as tauriListen } from '@tauri-apps/api/event';
import { frontendIpcActivity } from './diagnostics';
import { extractIpcErrorMessage } from './errors';
import { noteSavedText } from './unsavedText';
import { isBrowserDevSession, sessionEmit, sessionInvoke, sessionListen } from './devSession';

import type { CommandArgs, EventHandler, UnlistenFn } from './tauri.types';
export type * from './tauri.types';

declare const __APP_VERSION__: string;

type MockRuntime = typeof import('./tauri.dev');
let mockRuntime: MockRuntime | undefined;
let mockLoading: Promise<MockRuntime> | undefined;

function loadMockRuntime(): Promise<MockRuntime> {
  if (import.meta.env.PROD) return Promise.reject(new Error('Browser mock is unavailable in production'));
  return mockLoading ??= import('./tauri.dev').then((runtime) => {
    mockRuntime = runtime;
    return runtime;
  }).catch((error) => {
    mockLoading = undefined;
    throw error;
  });
}

function hasTauriInternals(): boolean {
  if (typeof window === 'undefined') return false;
  const maybeWindow = window as Window & {
    __TAURI_INTERNALS__?: { invoke?: unknown };
  };
  return typeof maybeWindow.__TAURI_INTERNALS__?.invoke === 'function';
}

export function isTauriRuntime(): boolean {
  return hasTauriInternals();
}

/**
 * A command rejected with `consent_required` means the stored consent no longer
 * permits it. Refresh the consent state so gated controls dim and hints appear.
 * This never opens the dialog: background calls hit this too, and only a user
 * action should prompt. Loaded lazily to avoid an import cycle.
 */
let consentRefreshQueued = false;
function noteConsentRejection(command: string, error: unknown): void {
  if (command === 'get_consent_state' || consentRefreshQueued) return;
  void import('./legal/consent').then(({ isConsentRequiredError }) => {
    if (!isConsentRequiredError(error)) return;
    consentRefreshQueued = true;
    return import('./legal/consentStore.svelte')
      .then(({ loadConsent }) => loadConsent())
      .finally(() => setTimeout(() => { consentRefreshQueued = false; }, 5000));
  }).catch(() => {});
}

export function invoke<T = unknown>(command: string, args?: CommandArgs): Promise<T> {
  const started = frontendIpcActivity.start(command);
  let request: Promise<T>;
  if (hasTauriInternals()) request = tauriInvoke<T>(command, args);
  else if (isBrowserDevSession()) request = sessionInvoke<T>(command, args);
  else if (mockRuntime) request = mockRuntime.devInvoke<T>(command, args);
  else request = loadMockRuntime().then((mock) => mock.devInvoke<T>(command, args));
  return request.then(
    (value) => { frontendIpcActivity.finish(command, started, true); noteSavedText(command, args); return value; },
    (error) => {
      frontendIpcActivity.finish(command, started, false, extractIpcErrorMessage(error));
      noteConsentRejection(command, error);
      throw error;
    },
  );
}

const startingListeners = new Set<Promise<unknown>>();

/** Resolves when every listener asked for so far receives events. */
export async function listenersReady(): Promise<void> {
  while (startingListeners.size) await Promise.allSettled(startingListeners);
}

export function listen<T>(
  event: string,
  handler: EventHandler<T>,
): Promise<UnlistenFn> {
  const starting = startListening(event, handler);
  startingListeners.add(starting);
  const settled = () => { startingListeners.delete(starting); };
  starting.then(settled, settled);
  return starting;
}

function startListening<T>(event: string, handler: EventHandler<T>): Promise<UnlistenFn> {
  if (isBrowserDevSession()) return sessionListen<T>(event, handler);
  if (hasTauriInternals()) {
    return tauriListen<T>(event, handler as Parameters<typeof tauriListen<T>>[1]);
  }
  if (mockRuntime) return mockRuntime.devListen<T>(event, handler);
  return loadMockRuntime().then((mock) => mock.devListen<T>(event, handler));
}

export function emit<T>(event: string, payload?: T): Promise<void> {
  if (isBrowserDevSession()) return sessionEmit(event, payload);
  if (hasTauriInternals()) {
    return tauriEmit(event, payload);
  }
  if (mockRuntime) return mockRuntime.devEmit(event, payload);
  return loadMockRuntime().then((mock) => mock.devEmit(event, payload));
}

export function getVersion(): Promise<string> {
  return Promise.resolve(__APP_VERSION__);
}
