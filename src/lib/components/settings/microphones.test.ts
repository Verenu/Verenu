import { describe, expect, it } from 'vitest';
import { currentMicrophone, pickableMicrophones, testVerdict, type MicrophoneChoices } from './microphones';

const choices: MicrophoneChoices = {
  default_name: 'Desk Mic',
  devices: [
    { id: 'sysdefault:CARD=Desk', name: 'Desk Mic', system: false },
    { id: 'pulse', name: 'PulseAudio', system: true },
    { id: 'front:CARD=Desk,DEV=0', name: 'Desk Mic, front channels', system: true },
  ],
};
const ids = (saved: string, everything = false) => pickableMicrophones(choices, saved, everything).map((device) => device.id);

describe('microphone choices', () => {
  it('hides plumbing, but never the device someone already uses', () => {
    expect(ids('')).toEqual(['sysdefault:CARD=Desk']);
    expect(ids('pulse')).toEqual(['sysdefault:CARD=Desk', 'pulse']);
    expect(ids('', true)).toHaveLength(3);
  });

  it('names the saved device, and says when it is unplugged', () => {
    expect(currentMicrophone(choices, 'front:CARD=Desk,DEV=0', true)).toEqual({ name: 'Desk Mic, front channels', missing: false });
    expect(currentMicrophone(choices, 'sysdefault:CARD=Travel', true)).toEqual({ name: 'Travel', missing: true });
    expect(currentMicrophone(choices, 'sysdefault:CARD=Travel', false).missing).toBe(false);
    expect(currentMicrophone(choices, '', true).missing).toBe(false);
  });

  it('turns a test into one plain sentence', () => {
    expect(testVerdict(0)).toMatch(/Nothing heard/);
    expect(testVerdict(0.05)).toMatch(/Very quiet/);
    expect(testVerdict(0.4)).toBe('Sounds good.');
    expect(testVerdict(1)).toMatch(/distort/);
  });
});
