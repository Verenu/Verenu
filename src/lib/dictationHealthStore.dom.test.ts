import { beforeEach, describe, expect, it, vi } from 'vitest';

const listeners = vi.hoisted(() => new Map<string, (event: { payload: unknown }) => void>());
vi.mock('./tauri', () => ({ invoke: vi.fn(async () => null), listen: vi.fn(async (name: string, run: (event: { payload: unknown }) => void) => { listeners.set(name, run); return () => {}; }) }));

import type { ReadinessInput } from './dictationReadiness';
import { dictationHealth, startDictationFailureTracking } from './dictationHealthStore.svelte';

const input = (provider: 'groq' | 'openai'): ReadinessInput => ({
  transcriptionModel: provider === 'groq' ? 'groq/whisper-large-v3-turbo' : 'openai/gpt-transcribe', cleanupModel: provider === 'groq' ? 'groq/qwen/qwen3.8-27b' : 'openai/gpt-6-luna',
  cleanupEnabled: true, keys: { groq: true, openai: true }, speechModels: [], cleanupModels: [], cleanupEngineInstalled: false, isOnline: true,
});
const choose = (provider: 'groq' | 'openai') => { dictationHealth.input = input(provider); window.dispatchEvent(new CustomEvent('verenu:models-changed')); };
function reject() {
  dictationHealth.input = input('groq');
  listeners.get('verenu:error')!({ payload: 'AUTH_401|provider=Groq|category=invalid_or_revoked_key|model=whisper-large-v3-turbo|request_id=-|status=401: Groq API key looks invalid or revoked.' });
  listeners.get('verenu:pipeline-failed')!({ payload: null });
}

describe('a key that was turned down', () => {
  beforeEach(() => {
    Object.assign(dictationHealth, { input: null, failure: null, refused: [] });
    return startDictationFailureTracking();
  });

  it('stays turned down when someone goes to another provider and comes back', () => {
    reject();
    expect(dictationHealth.refused).toEqual(['groq']);
    choose('openai');
    choose('groq');
    expect(dictationHealth.failure).toBeNull();
    expect(dictationHealth.refused).toEqual(['groq']);
  });

  it('is forgotten once that key is replaced or removed, and not for the key of another provider', () => {
    for (const name of ['verenu:api-key-saved', 'verenu:api-key-deleted']) {
      reject();
      window.dispatchEvent(new CustomEvent(name, { detail: { provider: 'openai' } }));
      expect(dictationHealth.refused).toEqual(['groq']);
      window.dispatchEvent(new CustomEvent(name, { detail: { provider: 'groq' } }));
      expect(dictationHealth.refused).toEqual([]);
    }
  });

  it('is forgotten after a dictation worked with that provider, and not with another one', () => {
    reject();
    choose('openai');
    listeners.get('verenu:transcribed')!({ payload: '' });
    expect(dictationHealth.refused).toEqual(['groq']);
    choose('groq');
    listeners.get('verenu:transcribed')!({ payload: '' });
    expect(dictationHealth.refused).toEqual([]);
  });
});
