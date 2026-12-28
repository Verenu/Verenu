import { describe, expect, it } from 'vitest';
import { customProviderStore } from '../../customProviders.svelte';
import { dictationRoute } from './dictationRoute';
import type { ProviderId } from '../../settings';

const LOCAL_SPEECH = 'local/parakeet-v3';
const LOCAL_CLEANUP: ProviderId[] = ['local'];

describe('where a dictation goes', () => {
  it('only calls it private when both steps stay here', () => {
    expect(dictationRoute(LOCAL_SPEECH, LOCAL_CLEANUP)).toEqual({ headline: 'Your voice stays on this computer', detail: 'Free, private and works offline.' });
    const mixed = dictationRoute(LOCAL_SPEECH, ['groq']);
    expect(mixed.headline).toBe('Your voice stays on this computer. The text goes to Groq.');
    expect(mixed.detail).not.toMatch(/private|offline/);
  });

  it('names one service once and two services separately', () => {
    expect(dictationRoute('groq/whisper-large-v3', ['groq']).headline).toBe('Your voice goes to Groq');
    expect(dictationRoute('groq/whisper-large-v3', ['openai']).headline).toBe('Your voice goes to Groq. The text goes to OpenAI.');
  });

  it('says when cleanup is off', () => {
    expect(dictationRoute('groq/whisper-large-v3', []).detail).toContain('Cleanup is off');
    expect(dictationRoute('groq/whisper-large-v3', [], null, null, true).detail).toContain('Cleanup is not working');
  });

  it('names every service it may start with when it picks the fastest', () => {
    const route = dictationRoute('groq/whisper-large-v3-turbo', ['groq'], { providers: ['groq', 'openai'], how: 'fastest' });
    expect(route.headline).toBe('Your voice goes to Groq or OpenAI');
    expect(route.detail).toContain('whichever has been fastest');
    const compared = dictationRoute('groq/whisper-large-v3-turbo', ['groq'], { providers: ['groq', 'openai'], how: 'compared' });
    expect(compared.headline).toBe('Your voice goes to Groq and OpenAI');
  });

  it('never says your voice stays here while a compared model sends it away', () => {
    const route = dictationRoute(LOCAL_SPEECH, LOCAL_CLEANUP, { providers: ['openai'], how: 'compared' });
    expect(route).toEqual({ headline: 'Your voice goes to OpenAI', detail: 'Compared with the model on this computer.' });
    expect(dictationRoute(LOCAL_SPEECH, ['groq'], { providers: ['openai'], how: 'compared' }).headline)
      .toBe('Your voice goes to OpenAI. The text goes to Groq.');
    expect(dictationRoute(LOCAL_SPEECH, LOCAL_CLEANUP, { providers: [], how: 'compared' }).headline).toBe('Your voice stays on this computer');
  });

  it('says when a backup would send something away', () => {
    expect(dictationRoute(LOCAL_SPEECH, LOCAL_CLEANUP, null, { speech: ['groq'], cleanup: [] }))
      .toEqual({ headline: 'Your voice stays on this computer', detail: 'If speech fails, your voice goes to Groq.' });
    expect(dictationRoute(LOCAL_SPEECH, LOCAL_CLEANUP, null, { speech: ['groq', 'google'], cleanup: ['groq'] }).detail)
      .toBe('If speech fails, your voice goes to Groq or Gemini. If cleanup fails, the text goes to Groq.');
    expect(dictationRoute(LOCAL_SPEECH, LOCAL_CLEANUP, null, { speech: [], cleanup: ['groq', 'google'] }).detail).toBe('If cleanup fails, the text goes to Groq or Gemini.');
    expect(dictationRoute(LOCAL_SPEECH, [], null, { speech: [], cleanup: [] }).detail).toContain('works offline');
  });

  it('names every service that may clean up first', () => {
    const route = dictationRoute('groq/whisper-large-v3-turbo', ['groq', 'openai', 'google'], { providers: ['groq', 'openai'], how: 'fastest' });
    expect(route.headline).toBe('Your voice goes to Groq or OpenAI. The text goes to Groq, OpenAI or Gemini.');
    expect(dictationRoute('groq/whisper-large-v3-turbo', ['groq', 'google']).headline).toBe('Your voice goes to Groq. The text goes to Groq or Gemini.');
    expect(dictationRoute(LOCAL_SPEECH, ['groq', 'google']).headline).toBe('Your voice stays on this computer. The text goes to Groq or Gemini.');
  });

  it('never vouches for an app at an address on this computer', () => {
    const id = 'custom:12345678-1234-1234-8234-1234567890f1' as const;
    customProviderStore.providers = [{ id, name: 'Ollama', protocol: 'openai', base_url: 'http://localhost:11434/v1', requires_key: false, supports_transcription: true, supports_cleanup: true, auth_header: null, extra_headers: {}, body_overrides: null, transcription_models: ['whisper'], cleanup_models: ['llama'] }];
    const route = dictationRoute(`${id}/whisper`, []);
    expect(route.headline).toBe('Your voice goes to Ollama');
    expect(route.detail).not.toMatch(/free|private|offline/i);
    customProviderStore.providers = [];
  });
});
