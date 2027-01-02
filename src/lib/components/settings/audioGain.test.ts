import { describe, expect, it } from 'vitest';
import { defaultMicGain, HIGH_MIC_GAIN, micGainAdvice, shouldPersistMicGain } from './audioGain';

describe('mic gain persistence', () => {
  it.each([
    ['the default before settings loaded', 3.5, null, false, false],
    ['an explicit slider change', 4.2, null, true, true],
    ['a loaded value', 4.2, 4.2, false, false],
    ['a slider moved back to the saved value', 4.2, 4.2, true, false],
  ])('decides whether to save %s', (_case, value, saved, changed, expected) => {
    expect(shouldPersistMicGain(value, saved, changed)).toBe(expected);
  });
});

describe('default mic gain', () => {
  it('starts phones higher than desktops, inside the slider range', () => {
    expect(defaultMicGain(true)).toBeGreaterThan(defaultMicGain(false));
    expect(defaultMicGain(true)).toBeLessThanOrEqual(8);
    expect(defaultMicGain(false)).toBe(3.5);
  });
});

describe('mic gain advice', () => {
  it('stays quiet below the high-gain threshold', () => {
    expect(micGainAdvice(1, false)).toBeNull();
    expect(micGainAdvice(defaultMicGain(true), true)).toBeNull();
    expect(micGainAdvice(HIGH_MIC_GAIN - 0.1, false)).toBeNull();
  });

  it('suggests noise reduction only when it is off', () => {
    expect(micGainAdvice(HIGH_MIC_GAIN, false)).toMatch(/Turn on Noise reduction/);
    expect(micGainAdvice(8, true)).not.toMatch(/Turn on Noise reduction/);
    expect(micGainAdvice(8, true)).toMatch(/system microphone volume is too low/);
  });
});
