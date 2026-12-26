import { describe, expect, it } from 'vitest';
import { applyOmarchyPalette, effectiveAccent, resolvePalette, type OmarchyTheme } from './omarchyTheme';
import { CUSTOM_THEME_PRESETS, customPalette, normalizeCustomTheme } from './customTheme';
import { contrast, relativeLuminance } from './colorMath';
import { applyAccentTheme } from './accentTheme';

function fakeRoot() {
  const values = new Map<string, string>();
  return {
    values,
    root: {
      style: {
        getPropertyValue: (name: string) => values.get(name) ?? '',
        setProperty: (name: string, value: string) => void values.set(name, value),
        removeProperty: (name: string) => void values.delete(name),
      },
    } as unknown as HTMLElement,
  };
}

const solitude: OmarchyTheme = {
  name: 'solitude',
  mode: 'dark',
  colors: {
    accent: '#798186', background: '#101315', foreground: '#cacccc',
    red: '#565d60', bright_red: '#de6145', green: '#9fa5a9', bright_green: '#343d41',
    yellow: '#d9dbdc', bright_yellow: '#c9c2b4',
  },
};

describe('applyOmarchyPalette', () => {
  it('normalizes required colors and clears an invalid palette', () => {
    const { root, values } = fakeRoot();
    applyOmarchyPalette(root, { ...solitude, colors: { ...solitude.colors, background: ' #101315 ', foreground: ' #CACCCC ' } });
    expect(values.get('--paper')).toBe('#101315');
    expect(values.get('--danger')).toMatch(/^#[0-9a-f]{6}$/);
    applyOmarchyPalette(root, { ...solitude, colors: { background: 'bad', foreground: '#ffffff' } });
    expect(values.size).toBe(0);
  });
  it('themes surfaces, text, overlays, and shadows from the palette', () => {
    const { root, values } = fakeRoot();
    applyOmarchyPalette(root, solitude);
    expect(values.get('--paper')).toBe('#101315');
    expect(values.get('--ink')).toBe('#f4f4f4');
    expect(values.get('--overlay')).toContain('#000000');
    expect(values.get('--shadow-elev')).toContain('#000000');
  });

  it('takes status colors only from vivid palette entries', () => {
    const { root, values } = fakeRoot();
    applyOmarchyPalette(root, solitude);
    expect(values.get('--danger')).toBe('#de6145');
    // Solitude's greens and yellows are gray, so these come from the standard colors.
    expect(values.get('--success')).toBe('#a7d39b');
    expect(values.get('--warning')).toBe('#f2aa63');
  });

  it('pulls a low-contrast status color toward the text color', () => {
    const { root, values } = fakeRoot();
    applyOmarchyPalette(root, {
      name: 'dim', mode: 'dark',
      colors: { background: '#101315', foreground: '#e0e0e0', bright_red: '#5a0000' },
    });
    expect(values.get('--danger')).not.toBe('#5a0000');
    expect(values.get('--danger')).toMatch(/^#[0-9a-f]{6}$/);
  });

  it('keeps Omarchy text neutral instead of tinting it with the theme', () => {
    const { root, values } = fakeRoot();
    applyOmarchyPalette(root, { ...solitude, colors: { ...solitude.colors, foreground: '#c8e6c9' } });
    expect(values.get('--ink')).toBe('#f4f4f4');
    expect(values.get('--pill-fg')).toBe('#f4f4f4');
    expect(values.get('--ink-mute')).not.toContain('#101315');
    const light = fakeRoot();
    applyOmarchyPalette(light.root, { name: 'latte', mode: 'light', colors: { background: '#f2efe9', foreground: '#5a4a2a' } });
    expect(light.values.get('--ink')).toBe('#141414');
  });

  it('uses the typed text color for Custom palettes', () => {
    const { root, values } = fakeRoot();
    applyOmarchyPalette(root, customPalette({ background: '#0B3D2E', foreground: '#E6F4EA' }));
    expect(values.get('--ink')).toBe('#e6f4ea');
  });

  it('clears everything when the palette is removed', () => {
    const { root, values } = fakeRoot();
    applyOmarchyPalette(root, solitude);
    applyOmarchyPalette(root, null);
    expect(values.size).toBe(0);
  });
});

describe('Omarchy surfaces', () => {
  it('keeps cards lighter and the sidebar darker than the page when a light theme names them the other way around', () => {
    const { root, values } = fakeRoot();
    applyOmarchyPalette(root, { name: 'white', mode: 'light', colors: {
      background: '#fafafa', foreground: '#111111', lighter_background: '#c0c0c0', dark_background: '#ffffff',
    } });
    const luminance = (name: string) => relativeLuminance(values.get(name)!);
    expect(luminance('--bg-elev')).toBeGreaterThan(luminance('--paper'));
    expect(luminance('--sidebar-bg')).toBeLessThan(luminance('--paper'));
  });

  it('keeps surface colors someone typed, whichever way around they are', () => {
    const { root, values } = fakeRoot();
    applyOmarchyPalette(root, customPalette({ background: '#202020', foreground: '#FFFFFF', sidebar: '#303030', surface: '#101010' }));
    expect(values.get('--sidebar-bg')).toBe('#303030');
    expect(values.get('--bg-elev')).toBe('#101010');
  });

  it('gives dark palettes no card shadow and light ones a faint one', () => {
    const { root, values } = fakeRoot();
    applyOmarchyPalette(root, solitude);
    expect(values.get('--shadow-card')).toBe('none');
    applyOmarchyPalette(root, { name: 'latte', mode: 'light', colors: { background: '#f2efe9', foreground: '#5a4a2a' } });
    expect(values.get('--shadow-card')).toMatch(/^0 1px 2px /);
  });
});

describe('built-in themes', () => {
  const minimums = { '--ink': 7, '--ink-soft': 6, '--ink-mute': 4.5, '--ink-faint': 3 };

  it.each(CUSTOM_THEME_PRESETS)('$label is readable on every surface', ({ theme }) => {
    const { root, values } = fakeRoot();
    const palette = customPalette(theme);
    applyOmarchyPalette(root, palette);
    applyAccentTheme(root, effectiveAccent(null, palette));
    const color = (name: string) => values.get(name)!;
    for (const [text, minimum] of Object.entries(minimums)) {
      for (const surface of ['--paper', '--sidebar-bg', '--bg-elev']) {
        expect(contrast(color(text), color(surface)), `${text} on ${surface}`).toBeGreaterThanOrEqual(minimum);
      }
    }
    for (const status of ['--danger', '--success', '--warning']) {
      expect(contrast(color(status), color(`${status}-bg`)), status).toBeGreaterThanOrEqual(4.5);
    }
    expect(contrast(color('--voice'), color('--paper')), 'voice').toBeGreaterThanOrEqual(4.5);
    expect(contrast(color('--on-accent'), color('--accent')), 'on accent').toBeGreaterThanOrEqual(4.5);
    expect(color('--voice').toLowerCase(), 'the voice keeps a hue of its own').not.toBe(color('--ink').toLowerCase());
  });
});

describe('custom palettes', () => {
  const custom = { background: '#F2EFE9', foreground: '#2A2A2A', sidebar: null, surface: '#FFFFFF' };

  it('derives light or dark from the background', () => {
    expect(customPalette(custom)?.mode).toBe('light');
    expect(customPalette({ background: '#1E1E2E', foreground: '#CDD6F4' })?.mode).toBe('dark');
  });

  it('maps optional colors onto palette keys and skips unset ones', () => {
    const palette = customPalette(custom)!;
    expect(palette.colors.lighter_background).toBe('#ffffff');
    expect(palette.colors.dark_background).toBeUndefined();
  });

  it('rejects incomplete or malformed saved values', () => {
    expect(normalizeCustomTheme({ background: '#fff' })).toBeNull();
    expect(normalizeCustomTheme({ background: 'red', foreground: '#000000' })).toBeNull();
    expect(normalizeCustomTheme(null)).toBeNull();
  });

  it('only paints System, Omarchy, and Custom modes', () => {
    expect(resolvePalette('dark', solitude, normalizeCustomTheme(custom))).toBeNull();
    expect(resolvePalette('light', solitude, null)).toBeNull();
    expect(resolvePalette('system', solitude, normalizeCustomTheme(custom))).toBe(solitude);
    expect(resolvePalette('system', null, null)).toBeNull();
    expect(resolvePalette('omarchy', solitude, null)).toBe(solitude);
    expect(resolvePalette('custom', solitude, null)).toBeNull();
    expect(resolvePalette('custom', solitude, normalizeCustomTheme(custom))?.name).toBe('custom');
  });
});

describe('selected rows', () => {
  it.each(CUSTOM_THEME_PRESETS.map((preset) => [preset.label, preset.theme] as const))('%s shows them on the page and the sidebar', (_label, theme) => {
    const { root, values } = fakeRoot();
    applyOmarchyPalette(root, customPalette(theme));
    for (const surface of ['--paper', '--sidebar-bg']) {
      expect(contrast(values.get('--control-active')!, values.get(surface)!)).toBeGreaterThanOrEqual(1.12);
    }
  });
});

describe('effectiveAccent', () => {
  it('prefers a picked accent, then the palette accent, then its text color', () => {
    expect(effectiveAccent('#4F7FD8', solitude)).toBe('#4F7FD8');
    expect(effectiveAccent('#000000', solitude)).toBe('#798186'.toUpperCase());
    expect(effectiveAccent(null, customPalette({ background: '#1E1E2E', foreground: '#CDD6F4' }))).toBe('#CDD6F4');
    expect(effectiveAccent(null, { ...solitude, colors: { background: '#101315', foreground: '#cacccc' } })).toBeNull();
    const weak = customPalette({ background: '#182633', foreground: '#33445A' });
    expect(contrast(effectiveAccent(null, weak)!, '#182633')).toBeGreaterThanOrEqual(4.5);
    expect(effectiveAccent('#4F7FD8', null)).toBe('#4F7FD8');
    expect(effectiveAccent(null, null)).toBeNull();
  });
});
