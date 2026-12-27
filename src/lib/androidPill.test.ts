import { describe, expect, it } from 'vitest';
import { androidPillPlace, androidPillPosition } from './settings';

describe('Android pill position', () => {
  it('shows a dropped spot as one choice', () => {
    expect(androidPillPlace('free:0.2500,1.0000', 'keyboard-center')).toBe('free');
    expect(androidPillPlace('field', 'keyboard-center')).toBe('field');
    expect(androidPillPlace('screen-left', 'keyboard-center')).toBe('screen-left');
  });

  it('falls back when the saved value is unknown', () => {
    for (const value of [null, undefined, '', 'floating', 'free:2,0', 'free:0.5']) {
      expect(androidPillPlace(value, 'screen-bottom')).toBe('screen-bottom');
    }
  });

  it('keeps the spot the user already chose', () => {
    expect(androidPillPosition('free', 'free:0.2500,1.0000')).toBe('free:0.2500,1.0000');
    expect(androidPillPosition('free', 'field')).toMatch(/^free:/);
    expect(androidPillPosition('field', 'free:0.2500,1.0000')).toBe('field');
  });
});
