import { describe, expect, it } from 'vitest';
import {
  applyAccentTheme,
  foregroundForAccent,
  foregroundForDarkSurface,
  accentPickedInTheme,
  isAdaptiveDefaultAccent,
  isPlainInk,
  normalizeAccentColor,
  liveAccent,
  voiceForAccent,
} from './accentTheme';
import { READABLE, contrast, mixHex } from './colorMath';

describe('accent theme', () => {
  it('normalizes valid six-digit colors', () => {
    expect(normalizeAccentColor(' #4f7fd8 ')).toBe('#4F7FD8');
    expect(normalizeAccentColor('#abc')).toBeNull();
    expect(normalizeAccentColor('orange')).toBeNull();
  });

  it('treats only exact black and white as adaptive defaults', () => {
    expect(isAdaptiveDefaultAccent('#000000')).toBe(true);
    expect(isAdaptiveDefaultAccent('#ffffff')).toBe(true);
    expect(isAdaptiveDefaultAccent('#000001')).toBe(false);
    expect(isAdaptiveDefaultAccent('#FEFEFE')).toBe(false);
    // White picked in a theme is kept as white, and goes back to the default without one.
    expect(accentPickedInTheme('#ffffff')).toBe('#FEFEFE');
    expect(accentPickedInTheme('#4F7FD8')).toBe('#4F7FD8');
    expect(accentPickedInTheme(null)).toBeNull();
    expect(isPlainInk('#FEFEFE')).toBe(true);
    expect(isPlainInk('#4F7FD8')).toBe(false);
  });

  it('chooses a readable foreground for light and dark accents', () => {
    expect(foregroundForAccent('#F6D84A')).toBe('#17100C');
    expect(foregroundForAccent('#273A76')).toBe('#FFFFFF');
  });

  it('keeps an accent on the dark homepage tile, lightened only when it would be unreadable', () => {
    expect(foregroundForDarkSurface('#000000')).toBe('#FFFFFF');
    expect(foregroundForDarkSurface('#333333')).toBe('#FFFFFF');
    expect(foregroundForDarkSurface('#4A4644')).toBe('#FFFFFF');
    expect(foregroundForDarkSurface('#4F7FD8')).toBe('#4F7FD8');
    const purple = foregroundForDarkSurface('#2D1B69');
    expect(contrast(purple, '#141312')).toBeGreaterThanOrEqual(READABLE);
    expect(purple).not.toBe('#FFFFFF');
  });

  it('keeps a readable accent as the voice and moves a weak one toward the text', () => {
    expect(voiceForAccent('#8B6FD6', '#181825')).not.toBe('#ffffff');
    for (const paper of ['#ffffff', '#1e1e2e']) {
      for (const accent of ['#F6D84A', '#273A76', '#4F7FD8', '#000000', '#FFFFFF']) {
        const voice = voiceForAccent(accent, paper);
        expect(contrast(voice, mixHex(paper, voice, 0.14)), `${accent} on ${paper}`).toBeGreaterThanOrEqual(READABLE);
      }
    }
    expect(voiceForAccent('#8FA9FF', '#1e1e2e')).toBe('#8FA9FF');
  });

  it('leaves the accent for charts as it was picked unless it would vanish', () => {
    for (const paper of [null, '#1e1e2e', '#fdf6e3']) for (const accent of ['#4F7FD8', '#D9733B', '#398E94']) expect(liveAccent(accent, paper)).toBe(accent);
    expect(contrast(liveAccent('#14163A', '#1e1e2e'), '#1e1e2e')).toBeGreaterThanOrEqual(2);
    expect(liveAccent('#FFF6C0', null)).toMatch(/var\(--ink\)/);
  });

  it('mixes the voice with the text color on the stock page, which can change theme on its own', () => {
    expect(voiceForAccent('#F6D84A', null)).toMatch(/var\(--ink\)/);
  });

  it('uses the voice a theme brings until someone picks an accent', () => {
    const values = new Map([['--accent-theme-default', '#cdd6f4'], ['--voice-theme-default', '#89b4fa'], ['--paper', '#1e1e2e']]);
    const root = { style: {
      getPropertyValue: (name: string) => values.get(name) ?? '',
      setProperty: (name: string, value: string) => void values.set(name, value),
      removeProperty: (name: string) => void values.delete(name),
    } } as unknown as HTMLElement;
    applyAccentTheme(root, '#CDD6F4');
    expect(values.get('--voice')).toBe('#89B4FA');
    applyAccentTheme(root, '#F6D84A');
    expect(values.get('--voice')).toBe('#F6D84A');
    applyAccentTheme(root, null);
    expect(values.has('--voice')).toBe(false);
  });

  it('keeps focus outlines visible whatever accent is picked', () => {
    for (const [accent, paper] of [['#F5C518', '#FBFAF9'], ['#5B21B6', '#151413'], ['#268BD2', '#FDF6E3']]) {
      const values = new Map([['--paper', paper]]);
      const root = { style: {
        getPropertyValue: (name: string) => values.get(name) ?? '',
        setProperty: (name: string, value: string) => void values.set(name, value),
        removeProperty: (name: string) => void values.delete(name),
      } } as unknown as HTMLElement;
      applyAccentTheme(root, accent);
      expect(contrast(values.get('--focus')!, paper), `${accent} on ${paper}`).toBeGreaterThanOrEqual(3);
    }
  });
});
