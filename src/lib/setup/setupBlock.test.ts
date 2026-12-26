import { describe, expect, it } from 'vitest';
import { setupBlockDelayMs, setupBlockReason, type SetupBlockInput } from './setupBlock';

const at = (step: string | null, change: Partial<SetupBlockInput> = {}) => setupBlockReason({
  step,
  saveFailed: false,
  keySaveFailed: false,
  missingPermission: null,
  shortcutUnavailable: false,
  readiness: { kind: 'ready' },
  ...change,
});

describe('setupBlockReason', () => {
  it('names what stops the first dictation', () => {
    expect(at('try_it', { readiness: { kind: 'needs-key', provider: 'groq' } })).toBe('no_key');
    expect(at('try_it', { readiness: { kind: 'key-rejected', provider: 'groq' } })).toBe('invalid_key');
    expect(at('try_it', { readiness: { kind: 'needs-model' } })).toBe('model_not_selected');
    expect(at('try_it', { readiness: { kind: 'needs-engine' } })).toBe('model_not_selected');
    expect(at('try_it', { readiness: { kind: 'needs-download', modelId: 'm' } })).toBe('model_not_downloaded');
    expect(at('try_it', { readiness: { kind: 'downloading', modelId: 'm' } })).toBe('model_downloading');
    expect(at('try_it', { readiness: { kind: 'unsupported-language', modelId: 'm' } })).toBe('language_not_supported');
    expect(at('try_it', { readiness: { kind: 'ready' } })).toBeNull();
    expect(at('try_it', { readiness: { kind: 'checking' } })).toBeNull();
  });

  it('names a missing shortcut only when nothing else is in the way', () => {
    expect(at('try_it', { shortcutUnavailable: true })).toBe('shortcut_unavailable');
    expect(at('try_it', { shortcutUnavailable: true, readiness: { kind: 'needs-model' } })).toBe('model_not_selected');
    expect(at('language', { shortcutUnavailable: true })).toBeNull();
  });

  it('drops the error text of a failed download', () => {
    const readiness = { kind: 'download-failed', modelId: 'private', error: '/home/someone/models' } as const;
    expect(at('try_it', { readiness })).toBe('model_download_failed');
  });

  it('does not count a missing key while the user can still enter one', () => {
    const readiness = { kind: 'needs-key', provider: 'groq' } as const;
    expect(at('api_key', { readiness })).toBeNull();
    expect(at('api_key', { readiness, keySaveFailed: true })).toBe('key_not_saved');
    expect(at('api_key', { readiness: { kind: 'key-rejected', provider: 'groq' } })).toBe('invalid_key');
    expect(at('provider', { readiness })).toBeNull();
  });

  it('names the missing permission and gives time to grant it', () => {
    expect(at('permissions', { missingPermission: 'microphone' })).toBe('microphone_permission');
    expect(at('permissions', { missingPermission: 'accessibility' })).toBe('accessibility_permission');
    expect(at('permissions')).toBeNull();
    expect(setupBlockDelayMs('permissions')).toBeGreaterThan(setupBlockDelayMs('try_it'));
  });

  it('reports choices that could not be saved on any step', () => {
    expect(at('done', { saveFailed: true })).toBe('settings_not_saved');
  });
});
