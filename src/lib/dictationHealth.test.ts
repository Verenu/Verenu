import { describe, expect, it } from 'vitest';
import { dictationProblems, failureFromError, notSetUp } from './dictationHealth';
import type { ReadinessInput } from './dictationReadiness';

const groq: ReadinessInput = {
  transcriptionModel: 'groq/whisper-large-v3-turbo',
  cleanupModel: 'groq/qwen/qwen3.8-27b',
  cleanupEnabled: true,
  keys: { groq: true },
  speechModels: [],
  cleanupModels: [],
  cleanupEngineInstalled: false,
  isOnline: true,
};
const REJECTED = 'AUTH_401|provider=Groq|category=invalid_or_revoked_key|model=whisper-large-v3-turbo|request_id=-|status=401: Groq API key looks invalid or revoked. Re-enter it in Settings.';

describe('dictation problems', () => {
  it('is quiet when everything works', () => {
    expect(dictationProblems(groq)).toEqual([]);
  });

  it('says once that a service needs a key when it does both steps', () => {
    const problems = dictationProblems({ ...groq, keys: {} });
    expect(problems).toHaveLength(1);
    expect(problems[0]).toMatchObject({ level: 'blocked', title: 'Groq is not connected', fix: { kind: 'connect', provider: 'groq' } });
  });

  it('is only a warning when a backup covers for the missing key', () => {
    const [problem] = dictationProblems({ ...groq, keys: { openai: true }, transcriptionFallbacks: ['openai/gpt-4o-transcribe'], cleanupFallbacks: ['openai/gpt-6-luna'] });
    expect(problem.level).toBe('warning');
    expect(problem.detail).toContain('OpenAI does it instead');
  });

  it('explains a rejected key and offers to replace it', () => {
    const failure = failureFromError(REJECTED);
    expect(failure).toMatchObject({ kind: 'auth-401', provider: 'groq' });
    expect(dictationProblems(groq, { failure })[0]).toMatchObject({
      level: 'blocked', title: 'Groq did not accept your API key', fix: { kind: 'connect', provider: 'groq', label: 'Replace the key' },
    });
  });

  it('says who does the work while a key is not accepted, and that nothing is blocked', () => {
    const failure = failureFromError(REJECTED);
    const keys = { groq: true, openai: true };
    const [problem] = dictationProblems({ ...groq, keys, transcriptionFallbacks: ['openai/gpt-transcribe'], cleanupFallbacks: ['openai/gpt-6-luna'] }, { failure });
    expect(problem.level).toBe('warning');
    expect(problem.detail).toMatch(/For now, OpenAI does it instead\.$/);
    expect(problem.detail).not.toContain('dictation failed');
    // Another model of the same service has the same key.
    expect(dictationProblems({ ...groq, transcriptionFallbacks: ['groq/whisper-large-v3'] }, { failure })[0].level).toBe('blocked');
    const [speechOnly] = dictationProblems({ ...groq, keys, transcriptionFallbacks: ['openai/gpt-transcribe'] }, { failure });
    expect(speechOnly.detail).toMatch(/For now, OpenAI does it instead, without cleanup\.$/);
  });

  it('does not blame the last dictation for a key that was turned down before other models were chosen', () => {
    const earlier = { ...failureFromError(REJECTED)!, earlier: true };
    const [speech] = dictationProblems(groq, { failure: earlier });
    expect(speech).toMatchObject({ level: 'blocked', title: 'Groq did not accept your API key' });
    expect(speech.detail).not.toContain('last dictation');
    // Without cleanup a dictation still works.
    const [cleanup] = dictationProblems({ ...groq, keys: { groq: true, openai: true }, transcriptionModel: 'openai/gpt-transcribe' }, { failure: earlier });
    expect(cleanup.level).toBe('warning');
  });

  it('knows a new installation from one that lost its key', () => {
    const untouched = { ...groq, keys: {} };
    expect(notSetUp(untouched)).toBe(true);
    expect(notSetUp({ ...untouched, transcriptionModel: 'openai/gpt-transcribe' })).toBe(false);
    expect(notSetUp({ ...untouched, keys: { openai: true } })).toBe(false);
    // One that only does cleanup leaves the question where speech runs open.
    const custom = { id: 'custom:1', name: 'DeepSeek', requires_key: true, supports_transcription: false, supports_cleanup: true };
    expect(notSetUp({ ...untouched, keys: { 'custom:1': true }, customProviders: [custom] })).toBe(true);
    expect(notSetUp({ ...untouched, keys: { 'custom:1': true }, customProviders: [{ ...custom, supports_transcription: true }] })).toBe(false);
    expect(notSetUp({ ...untouched, transcriptionFallbacks: ['local/parakeet-v3'] })).toBe(false);
  });

  it('drops a failure once its service is no longer used', () => {
    const failure = failureFromError(REJECTED);
    const local = { ...groq, transcriptionModel: 'local/parakeet-v3', cleanupEnabled: false, cleanupModel: 'local/x', speechModels: [{ id: 'parakeet-v3', is_downloaded: true }] };
    expect(dictationProblems(local, { failure })).toEqual([]);
  });

  it('ignores errors that Models & providers cannot fix', () => {
    expect(failureFromError('Microphone access is blocked')).toBeNull();
    expect(failureFromError('No speech detected')).toBeNull();
  });

  it('tells an outage apart by whether there is a backup', () => {
    const outages = [{ providerId: 'groq', providerName: 'Groq' }];
    expect(dictationProblems(groq, { outages })[0].fix).toMatchObject({ kind: 'choose' });
    const [covered] = dictationProblems({ ...groq, keys: { groq: true, openai: true }, transcriptionFallbacks: ['openai/gpt-4o-transcribe'] }, { outages });
    expect(covered.fix).toBeNull();
    expect(covered.detail).toBe('You do not have to do anything. If Groq fails, OpenAI takes over. It costs about $0.27 an hour. Verenu goes back to Groq by itself.');
    expect(dictationProblems(groq, { outages: [{ providerId: 'xai', providerName: 'xAI' }] })).toEqual([]);
  });

  it('warns that cloud speech stops offline unless this computer can take over', () => {
    expect(dictationProblems({ ...groq, isOnline: false })[0].title).toBe('You are offline');
    const covered = { ...groq, isOnline: false, transcriptionFallbacks: ['local/parakeet-v3'], speechModels: [{ id: 'parakeet-v3', is_downloaded: true }] };
    expect(dictationProblems(covered)).toEqual([]);
  });

  it('names a speech model that was never downloaded', () => {
    expect(dictationProblems({ ...groq, transcriptionModel: 'local/parakeet-v3' })[0]).toMatchObject({ level: 'blocked', fix: { kind: 'download' } });
  });

  it('keeps cleanup trouble a warning, because dictation still works', () => {
    const [problem] = dictationProblems({ ...groq, cleanupModel: 'openai/gpt-6-luna' });
    expect(problem).toMatchObject({ level: 'warning', title: 'OpenAI is not connected, so cleanup is off' });
    expect(problem.detail).toMatch(/^Dictation works/);
    // Unless speech is out too.
    const both = dictationProblems({ ...groq, keys: {}, cleanupModel: 'openai/gpt-6-luna' });
    expect(both.map(({ level }) => level)).toEqual(['blocked', 'warning']);
    expect(both[1].detail).not.toContain('Dictation works');
  });
});
