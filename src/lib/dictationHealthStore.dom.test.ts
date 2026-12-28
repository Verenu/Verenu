import { beforeEach, describe, expect, it, vi } from 'vitest';

const listeners = vi.hoisted(() => new Map<string, (event: { payload: unknown }) => void>());
vi.mock('./tauri', () => ({ invoke: vi.fn(async () => null), listen: vi.fn(async (name: string, run: (event: { payload: unknown }) => void) => { listeners.set(name, run); return () => {}; }) }));

import type { ReadinessInput } from './dictationReadiness';
import { currentProblems, dictationHealth, startDictationFailureTracking } from './dictationHealthStore.svelte';

const input = (service: 'groq' | 'openai'): ReadinessInput => ({
  transcriptionModel: service === 'groq' ? 'groq/whisper-large-v3-turbo' : 'openai/gpt-transcribe', cleanupModel: service === 'groq' ? 'groq/qwen/qwen3.8-27b' : 'openai/gpt-6-luna',
  cleanupEnabled: true, keys: { groq: true, openai: true }, speechModels: [], cleanupModels: [], cleanupEngineInstalled: false, isOnline: true,
});
const titles = () => currentProblems().map(problem => problem.title);
const REJECTED = 'Groq did not accept your API key';
const choose = (service: 'groq' | 'openai') => { dictationHealth.input = input(service); window.dispatchEvent(new CustomEvent('verenu:models-changed')); };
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

  it('stays turned down when someone goes to another service and comes back', () => {
    reject();
    expect(titles()).toEqual([REJECTED]);
    choose('openai');
    expect(titles()).toEqual([]);
    choose('groq');
    expect(titles()).toEqual([REJECTED]);
    expect(currentProblems()[0].detail).not.toContain('last dictation');
  });

  it('is forgotten once that key is replaced or removed, and not for the key of another service', () => {
    for (const name of ['verenu:api-key-saved', 'verenu:api-key-deleted']) {
      reject();
      window.dispatchEvent(new CustomEvent(name, { detail: { provider: 'openai' } }));
      expect(titles()).toEqual([REJECTED]);
      window.dispatchEvent(new CustomEvent(name, { detail: { provider: 'groq' } }));
      expect(titles()).toEqual([]);
    }
  });

  it('is forgotten after a dictation worked with that service, and not with another one', () => {
    reject();
    choose('openai');
    listeners.get('verenu:transcribed')!({ payload: '' });
    choose('groq');
    expect(titles()).toEqual([REJECTED]);
    listeners.get('verenu:transcribed')!({ payload: '' });
    expect(titles()).toEqual([]);
  });
});
