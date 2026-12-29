import { describe, expect, it } from 'vitest';
import { everywhereStyle, formattingChoice, groupStyle } from './contextStyle';

const none = { cleanup_intensity: null, tone: null, contextual_formatting_override: null, contextual_formatting_disabled: false, send_phrase_override: null };
const defaults = { cleanup: 'medium', tone: 'casual', formatting: true, send: false };

describe('context style inheritance', () => {
  it('follows the Style page until Everywhere or the group sets a value', () => {
    expect(everywhereStyle(none, defaults)).toEqual(defaults);
    expect(everywhereStyle(null, defaults)).toEqual(defaults);
    expect(groupStyle(none, defaults)).toEqual({ ...defaults, own: { cleanup: null, tone: null, formatting: null, send: null } });
  });

  it('puts the group first, then Everywhere, then the default', () => {
    const inherited = everywhereStyle({ ...none, cleanup_intensity: 'light', tone: ' ' }, defaults);
    expect(inherited).toEqual({ cleanup: 'light', tone: 'casual', formatting: true, send: false });
    const group = groupStyle({ ...none, tone: 'formal' }, inherited);
    expect(group).toMatchObject({ cleanup: 'light', tone: 'formal', own: { cleanup: null, tone: 'formal' } });
  });

  it('lets a group turn the send phrase on or off for itself', () => {
    const on = everywhereStyle({ ...none, send_phrase_override: true }, defaults);
    expect(on.send).toBe(true);
    expect(groupStyle(none, on).send).toBe(true);
    expect(groupStyle({ ...none, send_phrase_override: false }, on)).toMatchObject({ send: false, own: { send: false } });
    expect(groupStyle({ ...none, send_phrase_override: true }, defaults).send).toBe(true);
  });

  it('reads formatting from the stored "disabled" flags', () => {
    expect(formattingChoice(none)).toBeNull();
    expect(formattingChoice({ ...none, contextual_formatting_override: true })).toBe(false);
    expect(formattingChoice({ ...none, contextual_formatting_override: false, contextual_formatting_disabled: true })).toBe(true);
    expect(formattingChoice({ ...none, contextual_formatting_disabled: true })).toBe(false);
  });
});
