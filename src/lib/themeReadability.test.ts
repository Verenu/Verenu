import { describe, expect, it } from 'vitest';
import { CUSTOM_THEME_PRESETS } from './customTheme';
import { readabilityIssues, resolvedColors } from './themeReadability';

const palette = { background: '#FFFFFF', foreground: '#1A1A1A', sidebar: null, surface: null };
const ids = (draft: Parameters<typeof readabilityIssues>[0]) => readabilityIssues(draft).map((issue) => issue.id);

describe('theme readability', () => {
  it('has nothing to say about the built-in themes', () => {
    for (const { label, theme } of CUSTOM_THEME_PRESETS) {
      // Solarized's own text color is a little weak on its sidebar, which is why Verenu darkens it.
      expect(ids({ palette: theme, accent: null }), label).toEqual(label === 'Solarized Light' ? ['text'] : []);
    }
  });

  it('names where text is weak, and the fix clears it', () => {
    const [issue] = readabilityIssues({ palette: { ...palette, foreground: '#CCCCCC' }, accent: null });
    expect(issue.message).toContain('background, sidebar and cards');
    expect(ids({ palette, accent: null, ...issue.fix })).toEqual([]);
  });

  it('points at a surface that no text color can share with the page', () => {
    const [issue] = readabilityIssues({ palette: { ...palette, sidebar: '#000000' }, accent: null });
    expect(issue.message).toContain('sidebar');
    expect(issue.fix.palette?.sidebar).toBeNull();
  });

  it('finds an accent that disappears, and moves it only as far as needed', () => {
    const [issue] = readabilityIssues({ palette, accent: '#F6D84A' });
    expect(issue.id).toBe('accent');
    expect(issue.fix.accent).not.toBe('#000000');
    expect(ids({ palette, accent: issue.fix.accent ?? null })).toEqual([]);
  });

  it('resolves the colors left on Auto', () => {
    const colors = resolvedColors(palette);
    expect(colors.sidebar).toMatch(/^#[0-9a-f]{6}$/);
    expect(colors.sidebar).not.toBe('#ffffff');
  });
});
