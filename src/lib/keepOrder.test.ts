import { describe, expect, it } from 'vitest';
import { keepOrder } from './keepOrder';

const kept = (before: string, after: string) => [...keepOrder([...before], [...after])].sort().join('');

describe('keepOrder', () => {
  it('keeps every shared key when the order is the same', () => {
    expect(kept('abcd', 'bxd')).toBe('bd');
  });
  it('drops as few keys as possible when some changed places', () => {
    expect(kept('abcde', 'eabcd')).toBe('abcd');
    expect(kept('abc', 'cba')).toHaveLength(1);
  });
  it('copes with nothing in common', () => {
    expect(kept('', 'ab')).toBe('');
    expect(kept('ab', 'cd')).toBe('');
  });
});
