import { describe, expect, it } from 'vitest';
import { planMoves, type Box, type Move } from './rearrange';

/** Stacks rows from `top`, 40 px each unless said otherwise. */
const stack = (keys: string, top = 100, height = 40): Box[] => [...keys].map((key, index) => ({ key, top: top + index * height, height }));
const all = (keys: string) => (key: string) => keys.includes(key);

/** Where a move is at `t`, from 0 to 1. */
function at({ kind, from, to, height }: Move, t: number) {
  const tall = kind === 'fold' ? height * (1 - t) : kind === 'unfold' ? height * t : height;
  const top = from + (to - from) * t;
  return { top, bottom: top + tall };
}

function expectNoCrossing(moves: Move[]) {
  for (const t of [0, 0.2, 0.5, 0.8, 1]) {
    const placed = moves.map((move) => ({ ...at(move, t), key: move.key })).filter((row) => row.bottom - row.top > 0.01).sort((a, b) => a.top - b.top);
    placed.slice(1).forEach((row, index) => {
      expect(row.top, `${placed[index].key} and ${row.key} at ${t}`).toBeGreaterThanOrEqual(placed[index].bottom - 0.01);
    });
  }
}

describe('planMoves', () => {
  const kinds = (moves: Move[]) => Object.fromEntries(moves.map((move) => [move.key, move.kind]));

  it('folds the rows that do not match and brings the rest up', () => {
    const moves = planMoves(stack('abcdef'), stack('bexy'), all('bexy'));
    expect(kinds(moves)).toEqual({ a: 'fold', b: 'glide', c: 'fold', d: 'fold', e: 'glide', f: 'fold', x: 'glide', y: 'glide' });
    // Later results follow from below the old list, in one piece.
    expect(moves.find((move) => move.key === 'x')).toMatchObject({ from: 340, fade: true });
    expectNoCrossing(moves);
  });

  it('opens the list again around the rows that were shown', () => {
    const moves = planMoves(stack('be'), stack('abcd'), all('abcdef'));
    expect(kinds(moves)).toEqual({ a: 'unfold', b: 'glide', c: 'unfold', d: 'unfold', e: 'leave' });
    expectNoCrossing(moves);
  });

  it('never lets rows cross when the lists have nothing or only something in common', () => {
    expectNoCrossing(planMoves(stack('abc'), stack('xyz'), all('xyz')));
    expectNoCrossing(planMoves(stack('ab'), stack('xb'), all('xb')));
    expectNoCrossing(planMoves(stack('abcd', 60, 90), stack('xbydz'), all('xbydz')));
  });

  it('copes with an empty list on either side', () => {
    expect(planMoves(stack('ab'), [], () => false).every((move) => move.kind === 'fold' && move.to === 100)).toBe(true);
    expect(planMoves([], stack('ab'), all('ab')).every((move) => move.fade)).toBe(true);
    expect(planMoves([], [], () => false)).toEqual([]);
  });
});
