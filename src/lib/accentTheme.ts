import { skipColorTransitions } from './colorTransitions';
import { READABLE, contrast, mixHex, readableOn, readableOnWash, relativeLuminance } from './colorMath';

export { relativeLuminance };

export const ACCENT_CHANGE_EVENT = 'verenu:accent-color-changed';

/** The colors offered beside Default in Settings. Nightly art is drawn for each of these. */
export const ACCENT_PRESETS = [
  { label: 'Blue', value: '#4F7FD8' },
  { label: 'Teal', value: '#398E94' },
  { label: 'Green', value: '#4F9C78' },
  { label: 'Amber', value: '#C9912E' },
  { label: 'Orange', value: '#D9733B' },
  { label: 'Rose', value: '#D2637A' },
  { label: 'Violet', value: '#8B6FD6' },
  { label: 'Slate', value: '#64748B' },
] as const;

const HEX_COLOR = /^#[0-9a-f]{6}$/i;
const ACCENT_PROPERTIES = [
  '--jap-50',
  '--jap-100',
  '--jap-200',
  '--jap-300',
  '--jap-400',
  '--jap-500',
  '--jap-600',
  '--jap-700',
  '--accent',
  '--accent-ink',
  '--accent-soft',
  '--on-accent',
  '--hero-accent',
  '--voice',
  '--voice-soft',
  '--live',
  '--focus',
] as const;

export function normalizeAccentColor(value: unknown): string | null {
  if (typeof value !== 'string') return null;
  const trimmed = value.trim();
  if (!HEX_COLOR.test(trimmed)) return null;
  return trimmed.toUpperCase();
}

export function isAdaptiveDefaultAccent(value: unknown): boolean {
  const normalized = normalizeAccentColor(value);
  return normalized === '#000000' || normalized === '#FFFFFF';
}

/**
 * Exact black and white are stored as "no accent", which a theme fills with its own. Someone who picks one of them in a
 * theme gets the neighboring color, which looks the same and stays.
 */
const PICKED: Record<string, string> = { '#000000': '#010101', '#FFFFFF': '#FEFEFE' };
export function accentPickedInTheme(value: string | null): string | null {
  const normalized = normalizeAccentColor(value);
  return normalized ? PICKED[normalized] ?? normalized : null;
}

export function isPlainInk(value: string | null): boolean {
  return isAdaptiveDefaultAccent(value) || Object.values(PICKED).includes(normalizeAccentColor(value) ?? '');
}

export function foregroundForAccent(hex: string): '#17100C' | '#FFFFFF' {
  const normalized = normalizeAccentColor(hex);
  if (!normalized) return '#FFFFFF';
  const luminance = relativeLuminance(normalized);
  const whiteContrast = 1.05 / (luminance + 0.05);
  const darkLuminance = relativeLuminance('#17100C');
  const darkContrast = (luminance + 0.05) / (darkLuminance + 0.05);
  return darkContrast >= whiteContrast ? '#17100C' : '#FFFFFF';
}

export function foregroundForDarkSurface(hex: string): string {
  const normalized = normalizeAccentColor(hex);
  if (!normalized) return '#FFFFFF';

  const values = [1, 3, 5].map((offset) => Number.parseInt(normalized.slice(offset, offset + 2), 16));
  const lightest = Math.max(...values);
  const isNearBlackNeutral = lightest <= 0x4d && lightest - Math.min(...values) <= 0x18;
  return isNearBlackNeutral ? '#FFFFFF' : readableOn(normalized, [DARK_SURFACE], READABLE, '#FFFFFF');
}

const DARK_SURFACE = '#141312';
const VOICE_WASH = 0.14;
const STOCK_PAPER = { light: '#FBFAF9', dark: '#151413' };
const STOCK_INK = { light: '#141312', dark: '#F4F3F0' };

/**
 * `--voice` is used for text and thin chart lines, so it is the accent moved just far enough toward the text
 * color to stay readable on the page and on its own wash.
 */
export function voiceForAccent(accent: string, paper: string | null): string {
  if (paper) return readableOnWash(accent, paper, VOICE_WASH, relativeLuminance(paper) <= 0.4 ? '#ffffff' : '#000000');
  return mixForStock(accent, (color, page) => contrast(color, mixHex(page, color, VOICE_WASH)) >= READABLE);
}

/** Bars and highlights are large, so they are the accent exactly as picked unless it would vanish into the page. */
const SEEN = 2;
export function liveAccent(accent: string, paper: string | null): string {
  if (paper) return readableOn(accent, [paper], SEEN, relativeLuminance(paper) <= 0.4 ? '#ffffff' : '#000000');
  return mixForStock(accent, (color, page) => contrast(color, page) >= SEEN);
}

/** The stock page can turn dark with the system at any time, so the mix has to work for both. */
function mixForStock(accent: string, works: (color: string, page: string) => boolean): string {
  const readable = (theme: 'light' | 'dark', ink: number) => works(mixHex(accent, STOCK_INK[theme], ink / 100), STOCK_PAPER[theme]);
  for (let ink = 0; ink < 100; ink += 5) {
    if (readable('light', ink) && readable('dark', ink)) {
      return ink ? `color-mix(in srgb, ${accent} ${100 - ink}%, var(--ink))` : accent;
    }
  }
  return 'var(--ink)';
}

/** The document root, or anything that collects custom properties the same way. */
export type TokenTarget = { style: Pick<CSSStyleDeclaration, 'getPropertyValue' | 'setProperty' | 'removeProperty'> };

export function applyAccentTheme(
  root: TokenTarget,
  value: string | null,
  _options: { animate?: boolean } = {},
): void {
  skipColorTransitions(root);
  const accent = normalizeAccentColor(value);

  if (!accent) {
    for (const property of ACCENT_PROPERTIES) root.style.removeProperty(property);
    return;
  }

  // A theme without an accent falls back to its text color. It brings its own voice instead, so live things keep a hue.
  const themeAccent = normalizeAccentColor(root.style.getPropertyValue('--accent-theme-default'));
  const themeVoice = accent === themeAccent ? normalizeAccentColor(root.style.getPropertyValue('--voice-theme-default')) : null;
  const paper = normalizeAccentColor(root.style.getPropertyValue('--paper'));
  const voice = voiceForAccent(themeVoice ?? accent, paper);

  const soft = (amount: number) => `color-mix(in srgb, ${accent} ${amount}%, var(--paper))`;
  const ink = (amount: number) => `color-mix(in srgb, ${accent} ${amount}%, var(--ink))`;
  const palette: Record<(typeof ACCENT_PROPERTIES)[number], string> = {
    '--jap-50': soft(6),
    '--jap-100': soft(14),
    '--jap-200': soft(30),
    '--jap-300': `color-mix(in srgb, ${accent} 68%, var(--bg-elev))`,
    '--jap-400': accent,
    '--jap-500': ink(88),
    '--jap-600': ink(78),
    '--jap-700': ink(68),
    '--accent': accent,
    '--accent-ink': ink(68),
    '--accent-soft': soft(14),
    '--on-accent': foregroundForAccent(accent),
    '--hero-accent': foregroundForDarkSurface(accent),
    '--voice': voice,
    '--live': liveAccent(accent, paper),
    '--focus': voiceForAccent(accent, paper),
    '--voice-soft': `color-mix(in srgb, ${voice} ${VOICE_WASH * 100}%, var(--paper))`,
  };

  for (const property of ACCENT_PROPERTIES) root.style.setProperty(property, palette[property]);
}
