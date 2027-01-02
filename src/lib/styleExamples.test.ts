import { describe, expect, it } from 'vitest';
import { cleanupName, SPOKEN_EXAMPLE, TONES, toneName, usesTone, writtenExample } from './styleExamples';

describe('style examples', () => {
  it('keeps the spoken words when cleanup is off, whatever the tone', () => {
    for (const tone of TONES) expect(writtenExample('none', tone.id)).toBe(SPOKEN_EXAMPLE);
    expect(usesTone('none')).toBe(false);
    expect(usesTone('rules')).toBe(false);
  });

  it('names stored values, including the retired Basic level and unknown ones', () => {
    expect(cleanupName('high')).toBe('Strong');
    expect(cleanupName('rules')).toContain('Basic');
    expect(toneName('very_casual')).toBe('Very casual');
    expect(writtenExample('medium', 'made-up')).toBe(writtenExample('medium', 'casual'));
  });
});
