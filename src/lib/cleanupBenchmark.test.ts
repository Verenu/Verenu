import { describe, expect, it } from 'vitest';
import { labelProblem, startingLabel, type BenchmarkCandidate } from './cleanupBenchmark';

const candidate = (values: Partial<BenchmarkCandidate> = {}): BenchmarkCandidate => ({
  id: 'a', created_at: '', raw: 'um hi', output: 'Hi.', intensity: 'light', profile: 'casual', suggested: ['list'], label: null, ...values,
});

describe('cleanup benchmark labels', () => {
  it('starts from what Verenu wrote and asks for a change', () => {
    const label = startingLabel(candidate());
    expect(label).toMatchObject({ verdict: 'bad', expected: 'Hi.', categories: ['list'] });
    expect(labelProblem(label, candidate())).toContain('matches what Verenu wrote');
    expect(labelProblem({ ...label, expected: ' ' }, candidate())).toContain('should have said');
    expect(labelProblem({ ...label, expected: 'Hello.' }, candidate())).toBe('');
    expect(labelProblem({ ...label, verdict: 'good' }, candidate())).toBe('');
  });

  it('asks for the level and tone only when history did not keep them', () => {
    const imported = candidate({ intensity: null, profile: null });
    const label = { ...startingLabel(imported), expected: 'Hello.' };
    expect(labelProblem(label, imported)).toContain('cleanup level');
    expect(labelProblem({ ...label, intensity: 'light' }, imported)).toContain('tone');
    expect(labelProblem({ ...label, intensity: 'light', profile: 'casual' }, imported)).toBe('');
  });

  it('reopens a saved label with its own text', () => {
    const saved = { verdict: 'bad' as const, expected: 'Hello.', note: 'n', categories: [], intensity: null, profile: null, split: 'dev' };
    expect(startingLabel(candidate({ label: saved }))).toEqual(saved);
  });
});
