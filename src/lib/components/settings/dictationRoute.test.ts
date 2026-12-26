import { describe, expect, it } from 'vitest';
import { dictationRoute } from './dictationRoute';

const LOCAL_SPEECH = 'local/parakeet-v3';
const LOCAL_CLEANUP = 'local/qwen2.5-3b-instruct';

describe('where a dictation goes', () => {
  it('only calls it private when both steps stay here', () => {
    expect(dictationRoute(LOCAL_SPEECH, LOCAL_CLEANUP)).toEqual({ headline: 'Your voice stays on this computer', detail: 'Free, private and works offline.' });
    const mixed = dictationRoute(LOCAL_SPEECH, 'groq/qwen/qwen3.8-27b');
    expect(mixed.headline).toBe('Your voice stays on this computer. The text goes to Groq.');
    expect(mixed.detail).not.toMatch(/private|offline/);
  });

  it('names one service once and two services separately', () => {
    expect(dictationRoute('groq/whisper-large-v3', 'groq/qwen/qwen3.8-27b').headline).toBe('Your voice goes to Groq');
    expect(dictationRoute('groq/whisper-large-v3', 'openai/gpt-6-luna').headline).toBe('Your voice goes to Groq. The text goes to OpenAI.');
  });

  it('says when cleanup is off', () => {
    expect(dictationRoute('groq/whisper-large-v3', null).detail).toContain('Cleanup is off');
  });

  it('names every service it may start with when it picks the fastest', () => {
    const route = dictationRoute('groq/whisper-large-v3-turbo', 'groq/qwen/qwen3.8-27b', { providers: ['groq', 'openai'], how: 'fastest' });
    expect(route.headline).toBe('Your voice goes to Groq or OpenAI');
    expect(route.detail).toContain('whichever has been fastest');
    const compared = dictationRoute('groq/whisper-large-v3-turbo', 'groq/qwen/qwen3.8-27b', { providers: ['groq', 'openai'], how: 'compared' });
    expect(compared.headline).toBe('Your voice goes to Groq and OpenAI');
  });

  it('never says your voice stays here while a compared model sends it away', () => {
    const route = dictationRoute(LOCAL_SPEECH, LOCAL_CLEANUP, { providers: ['openai'], how: 'compared' });
    expect(route).toEqual({ headline: 'Your voice goes to OpenAI', detail: 'Compared with the model on this computer.' });
    expect(dictationRoute(LOCAL_SPEECH, 'groq/qwen/qwen3.8-27b', { providers: ['openai'], how: 'compared' }).headline)
      .toBe('Your voice goes to OpenAI. The text goes to Groq.');
    expect(dictationRoute(LOCAL_SPEECH, LOCAL_CLEANUP, { providers: [], how: 'compared' }).headline).toBe('Your voice stays on this computer');
  });

  it('says when a backup would send something away', () => {
    expect(dictationRoute(LOCAL_SPEECH, LOCAL_CLEANUP, null, { speech: 'groq', cleanup: 'openai' }))
      .toEqual({ headline: 'Your voice stays on this computer', detail: 'If that fails, your voice goes to Groq.' });
    expect(dictationRoute(LOCAL_SPEECH, LOCAL_CLEANUP, null, { speech: null, cleanup: 'openai' }).detail).toBe('If cleanup fails, the text goes to OpenAI.');
    expect(dictationRoute(LOCAL_SPEECH, null, null, { speech: null, cleanup: null }).detail).toContain('works offline');
  });
});
