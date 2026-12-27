import { afterEach, describe, expect, it, vi } from 'vitest';
import { makeRoom, rollIn, rollOut, swap } from './roll';

const read = (css: string) => ({
  y: Number(/translateY\((-?[\d.]+)px/.exec(css)?.[1]),
  opacity: Number(/opacity: ([\d.]+)/.exec(css)?.[1]),
  blur: Number(/blur\(([\d.]+)px/.exec(css)?.[1]),
});

describe('rolling the dock', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('brings the next controls up from below, and the last ones down from above', () => {
    const node = document.createElement('div');
    expect(read(rollIn(node, { direction: 1 }).css(0)).y).toBeGreaterThan(0);
    expect(read(rollIn(node, { direction: -1 }).css(0)).y).toBeLessThan(0);
    expect(read(rollIn(node, { direction: 1 }).css(1))).toEqual({ y: 0, opacity: 1, blur: 0 });
  });

  it('sends the old controls out the other side, blurred and gone', () => {
    const node = document.createElement('div');
    document.body.append(node);
    const { css } = rollOut(node, { direction: 1 });
    expect(read(css(1))).toEqual({ y: 0, opacity: 1, blur: 0 });
    const gone = read(css(0));
    expect(gone.y).toBeLessThan(0);
    expect(gone.opacity).toBe(0);
    expect(gone.blur).toBeGreaterThan(0);
  });

  it('takes over from where a face already is', () => {
    vi.stubGlobal('getComputedStyle', () => ({ opacity: '0.25', transform: 'm' }));
    vi.stubGlobal('DOMMatrix', class { m42 = 30; });
    const { css } = rollOut(document.createElement('div'), { direction: 1 });
    expect(read(css(1))).toMatchObject({ y: 30, opacity: 0.25 });
    expect(read(css(0)).y).toBeLessThan(0);
  });

  it('only fades under reduced motion', () => {
    vi.stubGlobal('matchMedia', () => ({ matches: true }));
    const node = document.createElement('div');
    for (const { css } of [rollIn(node, { direction: 1 }), rollOut(node, { direction: 1 }), makeRoom(node), swap(node)]) expect(css(0.5)).toBe('opacity: 0.5');
  });
});
