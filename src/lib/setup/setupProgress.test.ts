import { describe, expect, it } from 'vitest';
import { parseSetupProgress, resumeScene } from './setupProgress';

const providers = ['groq', 'openai', 'google', 'local'];

describe('parseSetupProgress', () => {
  it('keeps a valid step and provider', () => {
    expect(parseSetupProgress({ step: 4, provider: 'google' }, providers)).toEqual({ step: 4, provider: 'google' });
  });

  it('drops an unknown provider but keeps the step', () => {
    expect(parseSetupProgress({ step: 2, provider: 'mystery' }, providers)).toEqual({ step: 2 });
  });

  it.each([null, undefined, 3, 'x', {}, { step: -1 }, { step: 1.5 }, { step: '2' }])('rejects %j', (raw) => {
    expect(parseSetupProgress(raw, providers)).toBeNull();
  });
});

describe('resumeScene', () => {
  const nothing = { asksPermission: false, engineReady: false, downloading: false };

  it('resumes where the user left off', () => {
    expect(resumeScene(0, nothing)).toBe('welcome');
    expect(resumeScene(1, nothing)).toBe('engine');
    expect(resumeScene(4, { ...nothing, engineReady: true })).toBe('try');
    expect(resumeScene(5, { ...nothing, engineReady: true })).toBe('choices');
    expect(resumeScene(7, { ...nothing, engineReady: true })).toBe('done');
  });

  it('never lands on the test without a key or a model on the way', () => {
    expect(resumeScene(4, nothing)).toBe('engine');
    expect(resumeScene(5, nothing)).toBe('engine');
    expect(resumeScene(2, nothing)).toBe('key');
  });

  it('waits for a download at the test, not at the end', () => {
    expect(resumeScene(7, { ...nothing, downloading: true })).toBe('try');
  });

  it('moves past the key once there is one, by way of permissions where they exist', () => {
    expect(resumeScene(2, { ...nothing, engineReady: true })).toBe('try');
    expect(resumeScene(2, { ...nothing, engineReady: true, asksPermission: true })).toBe('microphone');
    expect(resumeScene(3, { ...nothing, engineReady: true })).toBe('try');
  });

  it('asks for the typing permission only where there is one', () => {
    expect(resumeScene(6, { ...nothing, engineReady: true, asksPermission: true })).toBe('typing');
    expect(resumeScene(6, { ...nothing, engineReady: true })).toBe('done');
  });

  it('accepts steps saved by the longer setup it replaced', () => {
    expect(resumeScene(12, { ...nothing, engineReady: true })).toBe('done');
    expect(resumeScene(12, nothing)).toBe('engine');
  });
});
