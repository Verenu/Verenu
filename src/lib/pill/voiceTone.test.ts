import { describe, expect, it } from 'vitest';
import { contrast } from '../colorMath';
import { voiceTone } from './voiceTone';

describe('voiceTone', () => {
  it('keeps an accent that can be seen on the pill', () => {
    for (const body of ['#ffffff', '#fff', ' #FFF ']) expect(voiceTone('#4F7FD8', body)).toBe('#4F7FD8');
    expect(voiceTone('#B91C1C', '#fff')).toBe('#B91C1C');
    expect(voiceTone('#FF8F80', '#0f0e0e')).toBe('#FF8F80');
  });

  it('moves one that would disappear, but not further than it has to', () => {
    for (const [accent, body] of [['#F6D84A', '#ffffff'], ['#3A1010', '#0f0e0e'], ['#000000', '#0f0e0e'], ['#FFFFFF', '#ffffff']]) {
      const seen = contrast(voiceTone(accent, body), body);
      expect(seen).toBeGreaterThanOrEqual(3);
      expect(seen).toBeLessThan(4.5);
    }
  });
});
