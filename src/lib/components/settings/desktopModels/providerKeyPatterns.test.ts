import { describe, expect, it } from 'vitest';
import { providerOfKey } from './providerKeyPatterns';

describe('the provider of a pasted key', () => {
  it.each([
    ['gsk_example', 'groq'],
    ['AIzaExample', 'google'],
    ['AQ.example', 'google'],
    ['sk-proj-example', 'openai'],
    ['sk-or-v1-example', 'openrouter'],
    ['xai-example', 'xai'],
    ['0123456789abcdef0123456789abcdef', 'assemblyai'],
    ['  gsk_example\n', 'groq'],
    ['sk-ant-example', null],
    ['0123456789abcdef', null],
    ['', null],
  ])('reads %j as %s', (key, provider) => expect(providerOfKey(key)).toBe(provider));
});
