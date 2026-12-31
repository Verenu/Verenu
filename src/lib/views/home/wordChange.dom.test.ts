// @vitest-environment happy-dom
import { cleanup, render } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import WordChange from './WordChange.svelte';

type Props = { value: number; deleted: number; loaded: boolean };
let change: (next: Partial<Props>) => Promise<void>;

function start(initial: Partial<Props> = {}) {
  const { rerender } = render(WordChange, { value: 1000, deleted: 0, loaded: true, ...initial });
  change = rerender;
}
const later = (ms: number) => vi.advanceTimersByTimeAsync(ms);
const shown = () => [...document.querySelectorAll('.change')].map((node) => node.textContent);

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { cleanup(); vi.useRealTimers(); });

test('a dictation shows a plus and a delete a minus, each for a moment', async () => {
  start();
  expect(shown()).toEqual([]);
  await change({ value: 1012 });
  expect(shown()).toEqual(['+12']);
  await later(1800);
  expect(shown()).toEqual([]);
  await change({ value: 1000, deleted: 12 });
  expect(shown()).toEqual(['−12']);
  expect(document.querySelector('.change.less')).not.toBeNull();
});

test('quick deletes add up in one place', async () => {
  start();
  await change({ value: 990, deleted: 10 });
  await later(900);
  await change({ value: 970, deleted: 30 });
  expect(shown()).toEqual(['−30']);
  await later(1700);
  expect(shown()).toEqual(['−30']);
  await later(100);
  expect(shown()).toEqual([]);
});

test('a dictation right after a delete is its own news', async () => {
  start();
  await change({ value: 990, deleted: 10 });
  await change({ value: 995 });
  expect(shown()).toEqual(['+5']);
});

test('the first number and a correction by sync stay quiet', async () => {
  start({ value: 0, loaded: false });
  await change({ value: 238_000, loaded: true });
  expect(shown()).toEqual([]);
  await change({ value: 237_379 });
  expect(shown()).toEqual([]);
  // Both at once: only what was deleted is shown.
  await change({ value: 237_000, deleted: 8 });
  expect(shown()).toEqual(['−8']);
});

test('deleting something that does not change this number shows nothing, also later', async () => {
  start({ value: 50 });
  await change({ deleted: 20 });
  await change({ value: 45 });
  expect(shown()).toEqual([]);
});
