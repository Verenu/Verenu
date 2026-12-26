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

  it('says when clean-up is off', () => {
    expect(dictationRoute('groq/whisper-large-v3', null).detail).toContain('Clean-up is off');
  });
});
