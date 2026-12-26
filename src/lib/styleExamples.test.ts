import { describe, expect, it } from 'vitest';
import { CLEANUP_LEVELS, cleanupName, SPOKEN_EXAMPLE, TONES, toneName, usesTone, writtenExample } from './styleExamples';

describe('style examples', () => {
  it('shows a different sentence for every AI level and tone', () => {
    const samples = CLEANUP_LEVELS.filter((level) => usesTone(level.id))
      .flatMap((level) => TONES.map((tone) => writtenExample(level.id, tone.id)));
    expect(samples).toHaveLength(9);
    expect(new Set(samples).size).toBe(9);
  });

  it('keeps the spoken words when cleanup is off, whatever the tone', () => {
    for (const tone of TONES) expect(writtenExample('none', tone.id)).toBe(SPOKEN_EXAMPLE);
    expect(usesTone('none')).toBe(false);
    expect(usesTone('rules')).toBe(false);
  });

  it('gets shorter as cleanup gets stronger', () => {
    for (const tone of TONES) {
      const lengths = CLEANUP_LEVELS.map((level) => writtenExample(level.id, tone.id).length);
      expect([...lengths].sort((a, b) => b - a)).toEqual(lengths);
    }
  });

  it('names stored values, including the retired Basic level and unknown ones', () => {
    expect(cleanupName('high')).toBe('Strong');
    expect(cleanupName('rules')).toContain('Basic');
    expect(toneName('very_casual')).toBe('Very casual');
    expect(writtenExample('medium', 'made-up')).toBe(writtenExample('medium', 'casual'));
  });
});
