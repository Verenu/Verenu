import { afterEach, describe, expect, it } from 'vitest';
import { customProviderStore } from '../../customProviders.svelte';
import { alsoHeardBy, refusedRoute, stepRoute } from './dictationRoute';

const line = (...args: Parameters<typeof stepRoute>) => { const { lead, text } = stepRoute(...args); return `${lead} ${text}`; };

describe('where each step of a dictation goes', () => {
  afterEach(() => { customProviderStore.providers = []; });

  it('says it stays here only when nothing outside this computer does the step', () => {
    expect(line('voice', ['local'])).toBe('On this computer. Your voice stays here.');
    expect(line('text', ['local'])).toBe('On this computer. The text stays here.');
    expect(line('text', ['apple-intelligence'])).toBe('On this computer. The text stays here.');
    expect(line('voice', ['groq'])).toBe('Online. Your voice goes to Groq.');
    expect(line('text', ['openai'])).toBe('Online. The text goes to OpenAI.');
  });

  it('names every service it may start with', () => {
    expect(line('voice', ['groq', 'openai'])).toBe('Online. Your voice goes to Groq or OpenAI.');
    expect(line('text', ['groq', 'openai', 'google'])).toBe('Online. The text goes to Groq, OpenAI or Gemini.');
  });

  it('says both hear it when two are compared, and not all three when there are more', () => {
    expect(line('voice', ['groq', 'openai'], { compared: true })).toBe('Online. Your voice goes to both Groq and OpenAI.');
    expect(line('voice', ['groq', 'openai', 'google'], { compared: true })).toBe('Online. Your voice goes to Groq, OpenAI or Gemini.');
    // Two models of one service are still one service.
    expect(line('voice', ['groq'], { compared: true })).toBe('Online. Your voice goes to Groq.');
  });

  it('never says your voice stays here while a compared service hears it', () => {
    expect(line('voice', ['local', 'openai'], { compared: true })).toBe('Online. Your voice goes to OpenAI, to compare with this computer.');
  });

  it('says when a backup would send something away', () => {
    expect(line('voice', ['local'], { awayBackups: ['groq'] })).toBe('On this computer. Your voice stays here. If that fails, it goes to Groq.');
    expect(line('text', ['local'], { awayBackups: ['groq', 'google'] })).toBe('On this computer. The text stays here. If that fails, it goes to Groq or Gemini.');
  });

  it('mentions the backups of an online service without naming them, and says when it only fills in', () => {
    expect(line('voice', ['groq'], { awayBackups: ['openai'] })).toBe('Online. Your voice goes to Groq, or to a backup if that fails.');
    // A backup at the same service is no news.
    expect(line('voice', ['groq'], { awayBackups: ['groq'] })).toBe('Online. Your voice goes to Groq.');
    expect(line('text', ['openai'], { forNow: true, awayBackups: ['groq'] })).toBe('Online. The text goes to OpenAI for now.');
    expect(line('text', ['local'], { forNow: true })).toBe('On this computer. The text stays here for now.');
    expect(line('text', ['groq'], { merges: true })).toBe('Online. The text goes to Groq to be merged.');
  });

  it('names who does the step while the chosen service turns its key down', () => {
    expect(refusedRoute('groq', 'local')).toEqual({ place: 'here', lead: 'On this computer for now.', text: 'Groq is asked first, but does not accept your key.' });
    expect(refusedRoute('groq', 'openai').text).toBe('Groq does not accept your key, so OpenAI does it for now.');
    expect(refusedRoute('groq', null).text).toBe('Groq does not accept your key, so your words are typed as you said them.');
  });

  it('never vouches for an app at an address on this computer', () => {
    const id = 'custom:12345678-1234-1234-8234-1234567890f1' as const;
    customProviderStore.providers = [{ id, name: 'Ollama', protocol: 'openai', base_url: 'http://localhost:11434/v1', requires_key: false, supports_transcription: true, supports_cleanup: true, auth_header: null, extra_headers: {}, body_overrides: null, transcription_models: ['whisper'], cleanup_models: ['llama'] }];
    const route = stepRoute('voice', [id]);
    expect(`${route.lead} ${route.text}`).toBe('Another app on this computer. Your voice goes to Ollama.');
    expect(route.place).toBe('app');
    expect(route.text).not.toMatch(/stays|private|offline/i);
    // One that is really online decides it.
    expect(stepRoute('voice', [id, 'groq']).place).toBe('online');
  });

  it('lists the services that hear a dictation besides the chosen one', () => {
    expect(alsoHeardBy('groq', { providers: ['groq'], how: 'fastest' })).toEqual([]);
    expect(alsoHeardBy('groq', { providers: ['groq', 'openai'], how: 'fastest' })).toEqual(['groq', 'openai']);
    expect(alsoHeardBy('local', { providers: ['openai'], how: 'compared' })).toEqual(['openai']);
    expect(alsoHeardBy('local', { providers: [], how: 'compared' })).toEqual([]);
  });
});
