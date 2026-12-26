import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { createAudioStatus } from './audioStatus';

beforeEach(() => { vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'performance'] }); });
afterEach(() => { vi.useRealTimers(); });

function setup() {
  const seen: string[] = [];
  const audio = createAudioStatus((status) => seen.push(status));
  audio.start();
  return { audio, seen };
}

it('stays quiet during the start grace, then reports a silent room only once it is stable', () => {
  const { audio, seen } = setup();
  audio.level(0.0002);
  vi.advanceTimersByTime(799);
  expect(seen).toEqual([]);
  audio.level(0.0002);
  vi.advanceTimersByTime(1);
  expect(seen).toEqual([]);
  vi.advanceTimersByTime(900);
  expect(seen).toEqual(['unheard']);
});

it('reports detected speech at once and a dead microphone after the debounce', () => {
  const { audio, seen } = setup();
  audio.speech();
  expect(seen).toEqual(['healthy']);
  audio.level(0);
  vi.advanceTimersByTime(599);
  expect(seen).toEqual(['healthy']);
  vi.advanceTimersByTime(1);
  expect(seen).toEqual(['healthy', 'muted']);
  audio.level(0.01);
  expect(seen).toEqual(['healthy', 'muted', 'healthy']);
});

it('forgets everything when it stops', () => {
  const { audio, seen } = setup();
  audio.speech();
  audio.stop();
  expect(seen).toEqual(['healthy', 'starting']);
  audio.level(0);
  audio.speech();
  vi.advanceTimersByTime(5000);
  expect(seen).toEqual(['healthy', 'starting']);
  expect(audio.heard).toBe(false);
});
