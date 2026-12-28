import { describe, expect, it } from 'vitest';
import { androidColor } from './native';
import { phoneAppLabel } from './phone.svelte';
import { pillSpace } from './pill';
import { voiceSentence, voiceServices } from './voice';
import { limitHover } from '../../../scripts/touch-hover.mjs';

describe('androidColor', () => {
  it('reads the forms a stylesheet or a built stylesheet gives', () => {
    expect(androidColor('rgba(0, 0, 0, 0.62)')).toBe('#9e000000');
    expect(androidColor('rgb(21, 20, 19)')).toBe('#ff151413');
    expect(androidColor(' #0000009e ')).toBe('#9e000000');
    expect(androidColor('#fcfcfa')).toBe('#fffcfcfa');
    expect(androidColor('#0009')).toBe('#99000000');
  });
  it('gives nothing for a color it cannot read', () => {
    expect(androidColor('')).toBeNull();
    expect(androidColor('oklch(0.5 0 0)')).toBeNull();
  });
});

describe('pillSpace', () => {
  const at = (left: number, top: number) => ({ left, top, right: left + 56, bottom: top + 56 });
  it('makes room beside the last row for a pill near an edge', () => {
    expect(pillSpace(at(344, 536), 412, 600)).toEqual({ left: 0, right: 64, lift: 0 });
    expect(pillSpace(at(12, 536), 412, 600)).toEqual({ left: 64, right: 0, lift: 0 });
  });
  it('lifts the last row over a pill in the middle', () => {
    expect(pillSpace(at(178, 536), 412, 600)).toEqual({ left: 0, right: 0, lift: 72 });
  });
  it('leaves the row alone when the pill is hidden, higher up, or over the keyboard', () => {
    const none = { left: 0, right: 0, lift: 0 };
    expect(pillSpace(null, 412, 600)).toEqual(none);
    expect(pillSpace(at(344, 300), 412, 600)).toEqual(none);
    expect(pillSpace(at(344, 610), 412, 600)).toEqual(none);
    expect(pillSpace(at(344, 597), 412, 600)).toEqual(none);
    // Right above the field that is being typed in.
    expect(pillSpace(at(344, 476), 412, 600)).toEqual(none);
  });
});

describe('voiceSentence', () => {
  const input = (patch: object) => ({
    keys: { groq: true, openai: true }, speechModels: [], customProviders: [],
    transcriptionModel: 'groq/whisper-large-v3-turbo', transcriptionFallbacks: [], dualTranscriptionEnabled: false, ...patch,
  }) as unknown as Parameters<typeof voiceSentence>[0];

  it('names only services that can run', () => {
    expect(voiceServices(input({ transcriptionFallbacks: ['openai/whisper-1'] }))).toEqual(['groq', 'openai']);
    expect(voiceServices(input({ keys: { groq: true }, transcriptionFallbacks: ['openai/whisper-1'] }))).toEqual(['groq']);
  });
  it('says who writes and who steps in', () => {
    expect(voiceSentence(input({}), null, 'quality')).toBe('Groq writes your words.');
    expect(voiceSentence(input({ transcriptionFallbacks: ['openai/whisper-1'] }), null, 'quality')).toBe('Groq writes your words. OpenAI steps in if it is down.');
    expect(voiceSentence(input({ transcriptionFallbacks: ['openai/whisper-1'] }), null, 'fastest')).toBe('Groq or OpenAI writes your words, whichever is faster.');
  });
  it('is honest when nothing can', () => {
    expect(voiceSentence(input({ keys: {} }), null, 'quality')).toBe('Nothing is chosen to write your words yet.');
  });
});

describe('limitHover', () => {
  const off = ":hover:where(:root:not([data-phone='true']) *)";
  it('limits hover to pages that are not the phone layout', () => {
    expect(limitHover('.a:hover .b')).toBe(`.a${off} .b`);
    expect(limitHover('.a:hover::before, .b:not(:hover)')).toBe(`.a${off}::before, .b:not(${off})`);
  });
  it('leaves names that only start like it, and hovers on a pseudo-element, alone', () => {
    expect(limitHover('.a:hover-card')).toBe('.a:hover-card');
    expect(limitHover('.a::-webkit-slider-thumb:hover')).toBe('.a::-webkit-slider-thumb:hover');
  });
});

describe('phoneAppLabel', () => {
  it('uses the name on this phone, and the useful part of the package for an app it does not have', () => {
    expect(phoneAppLabel('com.google.android.calendar', [{ exe: 'com.google.android.calendar', name: 'Calendar' }])).toBe('Calendar');
    expect(phoneAppLabel('com.Slack', [])).toBe('Slack');
    expect(phoneAppLabel('com.google.android.keep', [])).toBe('Keep');
    expect(phoneAppLabel('com.github.android', [])).toBe('Github');
  });
  it('leaves other names to the usual rules', () => {
    expect(phoneAppLabel('code.exe', [])).toBe('Code');
    expect(phoneAppLabel('T3 Code', [])).toBe('T3 Code');
  });
});
