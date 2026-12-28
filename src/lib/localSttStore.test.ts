import { beforeEach, describe, expect, it, vi } from 'vitest';

const ipc = vi.hoisted(() => ({
  listeners: new Map<string, (event: { payload: unknown }) => unknown>(),
  invoke: vi.fn(async (command: string) => (command === 'list_local_stt_models' ? [] : {})),
}));
vi.mock('./tauri', () => ({
  invoke: ipc.invoke,
  emit: vi.fn(),
  listen: vi.fn(async (name: string, handler: (event: { payload: unknown }) => unknown) => {
    ipc.listeners.set(name, handler);
    return () => {};
  }),
}));
vi.mock('./notifications', () => ({ ensureNotificationPermission: vi.fn(async () => {}) }));
vi.mock('./legal/consentStore.svelte', () => ({
  consentBlocked: () => false, handleConsentError: () => false, requireConsent: vi.fn(),
}));

import { cancelLocalModelDownload, downloadLocalModel, localSttStore, startLocalSttListeners } from './localSttStore.svelte';

const fail = (error: string) => ipc.listeners.get('local-stt-model-download-failed')!({ payload: { model_id: 'parakeet-v3', error } });

describe('speech model download errors', () => {
  beforeEach(async () => {
    localSttStore.downloadError = {};
    startLocalSttListeners();
    await vi.waitFor(() => expect(ipc.listeners.has('local-stt-model-download-failed')).toBe(true));
  });

  it('keeps the reason a download failed until it is retried', async () => {
    await fail('connection refused');
    expect(localSttStore.downloadError['parakeet-v3']).toContain('could not connect');
    await downloadLocalModel('parakeet-v3');
    expect(localSttStore.downloadError['parakeet-v3']).toBeUndefined();
  });

  it('does not call a cancelled download a failure', async () => {
    await cancelLocalModelDownload('parakeet-v3');
    await fail('download cancelled');
    expect(localSttStore.downloadError['parakeet-v3']).toBeUndefined();
  });

  it('reports a real failure after an earlier cancel', async () => {
    await cancelLocalModelDownload('parakeet-v3');
    await downloadLocalModel('parakeet-v3');
    await fail('connection refused');
    expect(localSttStore.downloadError['parakeet-v3']).toBeTruthy();
  });

  it('keeps the reason a download could not start', async () => {
    ipc.invoke.mockRejectedValueOnce('Not enough disk space');
    await downloadLocalModel('parakeet-v3');
    expect(localSttStore.downloadError['parakeet-v3']).toBeTruthy();
  });
});
