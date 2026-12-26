import { describe, expect, it } from 'vitest';
import { dictationProblems, failureFromError } from './dictationHealth';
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
    expect(covered.detail).toBe('You do not have to do anything. If Groq fails, OpenAI takes over. It costs about $0.18 to $0.36 an hour. Verenu goes back to Groq by itself.');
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
  });
});
