import { describe, expect, it } from 'vitest';
import { parseSetupProgress, resumeScene, SCENES, type Scene } from './setupProgress';

const providers = ['groq', 'openai', 'google', 'local'];

describe('parseSetupProgress', () => {
  it('keeps a valid step and provider', () => {
    expect(parseSetupProgress({ version: 2, step: 4, provider: 'google' }, providers)).toEqual({ step: 4, provider: 'google' });
  });

  it('drops an unknown provider but keeps the step', () => {
    expect(parseSetupProgress({ version: 2, step: 2, provider: 'mystery' }, providers)).toEqual({ step: 2 });
    expect(parseSetupProgress({ version: 2, step: 4, provider: 'local', downloading: ['moonshine-small', 3] }, providers)).toEqual({ step: 4, provider: 'local', downloading: ['moonshine-small'] });
    // Without names nobody knows which model that was.
    expect(parseSetupProgress({ version: 2, step: 4, provider: 'local', downloading: true }, providers)).toEqual({ step: 4, provider: 'local' });
  });

  it.each([
    [0, 'groq', 'welcome'], [1, 'groq', 'engine'], [2, 'groq', 'engine'], [3, 'groq', 'key'], [3, 'local', 'engine'],
    [3, undefined, 'engine'], [4, 'groq', 'microphone'], [12, 'local', 'microphone'],
  ])('reads step %i with %s from the longer setup as %s', (step, provider, scene) => {
    expect(parseSetupProgress({ step, provider, downloading: ['parakeet-v3'] }, providers)?.downloading).toBeUndefined();
    expect(parseSetupProgress({ step, provider }, providers)).toMatchObject({ step: SCENES.indexOf(scene as Scene) });
  });

  it.each([[5, 'choices'], [6, 'typing'], [7, 'done']])('reads step %i from before devices as %s', (step, scene) => {
    expect(parseSetupProgress({ version: 2, step, provider: 'local', downloading: ['parakeet-v3'] }, providers))
      .toEqual({ step: SCENES.indexOf(scene as Scene), provider: 'local', downloading: ['parakeet-v3'] });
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
    expect(resumeScene(7, { ...nothing, engineReady: true })).toBe('devices');
    expect(resumeScene(8, { ...nothing, engineReady: true })).toBe('done');
  });

  it('never lands on the test without a key or a model on the way', () => {
    expect(resumeScene(4, nothing)).toBe('engine');
    expect(resumeScene(5, nothing)).toBe('engine');
    expect(resumeScene(2, nothing)).toBe('key');
  });

  it('waits for a download at the test, not at the end', () => {
    expect(resumeScene(7, { ...nothing, downloading: true })).toBe('try');
    expect(resumeScene(8, { ...nothing, downloading: true })).toBe('try');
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

  it('accepts a step past the last screen', () => {
    expect(resumeScene(12, { ...nothing, engineReady: true })).toBe('done');
    expect(resumeScene(12, nothing)).toBe('engine');
  });
});
