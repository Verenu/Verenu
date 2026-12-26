import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { loadTimes } from './loadTimes';

beforeEach(() => {
  const saved = new Map<string, string>();
  vi.stubGlobal('localStorage', { getItem: (key: string) => saved.get(key) ?? null, setItem: (key: string, value: string) => saved.set(key, value) });
});
afterEach(() => vi.unstubAllGlobals());

it('expects each kind of model to take as long as last time', () => {
  const typical = loadTimes.expected('cleanup');
  loadTimes.remember('speech', 1234.4);
  expect(loadTimes.expected('speech')).toBe(1234);
  expect(loadTimes.expected('cleanup')).toBe(typical);
});

it('ignores the tail of a load that began while speaking, and nonsense', () => {
  const typical = loadTimes.expected('speech');
  loadTimes.remember('speech', 40);
  expect(loadTimes.expected('speech')).toBe(typical);
  localStorage.setItem('verenu:pill-load-ms', '{"speech":"soon"}');
  expect(loadTimes.expected('speech')).toBe(typical);
  localStorage.setItem('verenu:pill-load-ms', 'broken');
  expect(loadTimes.expected('speech')).toBe(typical);
});
