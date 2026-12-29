import { readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { ACCENT_PRESETS, normalizeAccentColor } from '../accentTheme';
import { CUSTOM_THEME_PRESETS, normalizeCustomTheme } from '../customTheme';
import { applyOmarchyPalette, effectiveAccent, resolvePalette, type OmarchyTheme } from '../omarchyTheme';
import { voiceTone } from './voiceTone';

/**
 * The native pill works its colors out by itself. This writes down what the page
 * makes of the same settings, and `native_pill/theme.rs` has to agree.
 * `UPDATE_PILL_GOLDEN=1 npm run test:unit -- nativeTheme` rewrites it.
 */
const GOLDEN = fileURLToPath(new URL('../../../src-tauri/src/pipeline/native_pill/theme.golden.json', import.meta.url));

/** What `theme.css` gives a page without a palette. */
function stock(theme: 'light' | 'dark') {
  const css = readFileSync(fileURLToPath(new URL('../../theme.css', import.meta.url)), 'utf8');
  const block = (selector: string) => {
    const from = css.indexOf(`${selector} {`);
    return css.slice(from, css.indexOf('\n}', from));
  };
  const token = (name: string): string => {
    for (const selector of theme === 'dark' ? [':root[data-theme="dark"]', ':root'] : [':root']) {
      const value = block(selector).match(new RegExp(`\\n  ${name}: ([^;]+);`))?.[1];
      if (value) return value.startsWith('var(') ? token(value.slice(4, -1)) : value;
    }
    throw new Error(name);
  };
  return token;
}

type Settings = { mode: string; accent: string | null; custom: unknown; omarchy: OmarchyTheme | null; dark: boolean };

function pageColors({ mode, accent, custom, omarchy, dark }: Settings) {
  const palette = resolvePalette(mode, omarchy, normalizeCustomTheme(custom));
  const own = new Map<string, string>();
  applyOmarchyPalette({
    style: {
      getPropertyValue: (name: string) => own.get(name) ?? '',
      setProperty: (name: string, value: string | null) => void own.set(name, value ?? ''),
      removeProperty: (name: string) => { own.delete(name); return ''; },
    },
  }, palette);
  const base = stock(mode === 'light' || mode === 'dark' ? mode : palette?.mode ?? (dark ? 'dark' : 'light'));
  const token = (name: string) => own.get(name) ?? base(name);
  const chosen = effectiveAccent(normalizeAccentColor(accent), palette);
  const hover = token('--pill-hover');
  return {
    body: token('--pill-bg'),
    ink: token('--pill-fg'),
    voice: chosen ? voiceTone(chosen, token('--pill-bg')) : base('--accent'),
    danger: token('--danger'),
    warning: token('--warning'),
    hover: hover.startsWith('rgba') ? Number(hover.match(/([\d.]+)\)$/)![1]) : Number(hover.match(/([\d.]+)%, transparent/)![1]) / 100,
  };
}

const themes: OmarchyTheme[] = [
  { name: 'plain', mode: 'dark', colors: { background: '#1a1b26', foreground: '#c0caf5' } },
  { name: 'full', mode: 'dark', colors: { background: '#1a1b26', foreground: '#c0caf5', dark_background: '#16161e', lighter_background: '#24283b', accent: '#7aa2f7', red: '#f7768e', bright_red: '#ff7a93', yellow: '#e0af68', orange: '#ff9e64' } },
  { name: 'reversed', mode: 'dark', colors: { background: '#101010', foreground: '#eeeeee', dark_background: '#303030', lighter_background: '#000000', accent: '#222222', bright_red: '#553333', yellow: '#665500' } },
  { name: 'day', mode: 'light', colors: { background: '#eff1f5', foreground: '#4c4f69', accent: '#1e66f5', red: '#d20f39', yellow: '#df8e1d' } },
  { name: 'pale', mode: 'light', colors: { background: '#fffdf5', foreground: '#999999', dark_background: '#f2efe4', accent: '#ffee88', orange: '#ffcc66' } },
  { name: 'broken', mode: 'dark', colors: { background: 'black', foreground: '#ffffff' } },
];
const accents = [null, '#000000', '#FFFFFF', '#010101', '#fefefe', 'teal', ...ACCENT_PRESETS.slice(0, 5).map((preset) => preset.value)];

const cases: Settings[] = [
  ...['light', 'dark', 'system', 'omarchy', 'custom', ''].flatMap((mode) => [false, true].flatMap((dark) =>
    accents.map((accent) => ({ mode, accent, custom: null, omarchy: null, dark })))),
  ...themes.flatMap((omarchy) => ['system', 'omarchy', 'light'].flatMap((mode) =>
    [null, '#000000', '#D9733B'].map((accent) => ({ mode, accent, custom: null, omarchy, dark: true })))),
  ...[
    ...CUSTOM_THEME_PRESETS.map((preset) => preset.theme),
    { background: '#777777', foreground: '#888888' },
    { background: '#ffffff', foreground: '#ffff00', sidebar: '#000000', surface: null },
    { background: '#12', foreground: '#ffffff' },
  ].flatMap((custom) => [null, '#FFFFFF', '#398E94'].map((accent) => ({ mode: 'custom', accent, custom, omarchy: null, dark: false }))),
];

describe('the native pill\'s colors', () => {
  it('are the ones the page would show', () => {
    const golden = cases.map((settings) => ({ ...settings, ...pageColors(settings) }));
    const text = `[\n${golden.map((entry) => JSON.stringify(entry)).join(',\n')}\n]\n`;
    if (process.env.UPDATE_PILL_GOLDEN) writeFileSync(GOLDEN, text);
    expect(readFileSync(GOLDEN, 'utf8')).toBe(text);
  });
});
