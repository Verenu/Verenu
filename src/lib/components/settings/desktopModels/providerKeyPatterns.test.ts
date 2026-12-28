import { describe, expect, it } from 'vitest';
import { providerOfKey } from './providerKeyPatterns';

describe('the provider of a pasted key', () => {
  it.each([
    ['gsk_example', 'groq'],
    ['AIzaExample', 'google'],
    ['AQ.example', 'google'],
    ['sk-proj-example', 'openai'],
    ['sk-svcacct-example', 'openai'],
    ['sk-or-v1-example', 'openrouter'],
    ['xai-example', 'xai'],
    ['  gsk_example\n', 'groq'],
    // Many providers give out keys like these, so nothing may be sent anywhere before someone says whose it is.
    ['sk-example', null],
    ['sk-0123456789abcdef0123456789abcdef', null],
    ['sk-ant-api03-example', null],
    ['0123456789abcdef0123456789abcdef', null],
    ['', null],
  ])('reads %j as %s', (key, provider) => expect(providerOfKey(key)).toBe(provider));
});
