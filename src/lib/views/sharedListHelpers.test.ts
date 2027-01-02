import { afterEach, describe, expect, it, vi } from 'vitest';
import { fmtDate, countCodePoints } from './sharedListHelpers';

describe('shared legacy list formatting', () => {
  afterEach(() => vi.useRealTimers());

  it('handles UTC timestamps and Unicode code points', () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-10-05T12:00:00Z'));
    expect(fmtDate('2026-10-05T11:00:00')).toBe('Today');
    expect(fmtDate('2026-10-04T11:00:00Z')).toBe('Yesterday');
    expect(countCodePoints('A😀')).toBe(2);
  });
});
