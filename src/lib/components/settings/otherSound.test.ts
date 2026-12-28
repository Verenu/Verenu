import { describe, expect, it } from 'vitest';
import { otherSoundChoice, otherSoundOptions, otherSoundSettings } from './otherSound';

const linux = { canLower: true, canPause: true };
const windows = { canLower: false, canPause: true };
const mac = { canLower: false, canPause: false };

describe('sound while dictating', () => {
  it('reads saved settings as one choice', () => {
    expect(otherSoundChoice({ volume: 100, pauses: false }, linux)).toBe('keep');
    expect(otherSoundChoice({ volume: 100, pauses: true }, linux)).toBe('pause');
    expect(otherSoundChoice({ volume: 25, pauses: false }, linux)).toBe('lower');
    expect(otherSoundChoice({ volume: 0, pauses: true }, linux)).toBe('mute');
    expect(otherSoundChoice({ volume: 100, pauses: true }, mac)).toBe('keep');
  });

  it('offers only what the computer can do', () => {
    expect(otherSoundOptions(linux).map(option => option.value)).toEqual(['keep', 'pause', 'lower', 'mute']);
    expect(otherSoundOptions(windows).map(option => option.value)).toEqual(['keep', 'pause', 'mute']);
    expect(otherSoundOptions(mac).map(option => option.value)).toEqual(['keep', 'mute']);
  });

  it('stops pausing as well when the music should keep playing', () => {
    expect(otherSoundSettings('keep', { volume: 0, pauses: true }, 25)).toEqual({ volume: 100, pauses: false });
  });

  it('replaces pausing with muting, but keeps both when someone chose both', () => {
    expect(otherSoundSettings('mute', { volume: 100, pauses: true }, 25)).toEqual({ volume: 0, pauses: false });
    expect(otherSoundSettings('lower', { volume: 0, pauses: true }, 40)).toEqual({ volume: 40, pauses: true });
  });
});
