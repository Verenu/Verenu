import { describe, expect, it } from 'vitest';
import { alsoHeardBy, isLoopback, runsHere } from './dictationRoute';

describe('who hears a dictation', () => {
  it('names every service outside this device when speech is shared', () => {
    expect(alsoHeardBy('groq', { providers: ['groq', 'openai'], how: 'fastest' })).toEqual(['groq', 'openai']);
    expect(alsoHeardBy('local', { providers: ['local', 'openai'], how: 'compared' })).toEqual(['openai']);
  });

  it('says nothing when the main model tells the whole story', () => {
    expect(alsoHeardBy('groq', null)).toEqual([]);
    expect(alsoHeardBy('groq', { providers: ['groq', 'local'], how: 'compared' })).toEqual([]);
    expect(alsoHeardBy('local', { providers: ['local', 'apple-intelligence'], how: 'compared' })).toEqual([]);
  });

  it('tells what runs on this device from an address on it', () => {
    expect(['local', 'apple-intelligence', 'groq'].map(id => runsHere(id as 'local'))).toEqual([true, true, false]);
    expect(['http://localhost:11434/v1', 'http://[::1]:1/v1', 'https://localhost.example.com/v1', 'nonsense'].map(isLoopback)).toEqual([true, true, false, false]);
  });
});
