import { skipColorTransitions } from './colorTransitions';
import { normalizeAccentColor, isAdaptiveDefaultAccent, type TokenTarget } from './accentTheme';
import { COMFORTABLE, READABLE, VISIBLE, channels, mixHex, readableOn, readableOnWash, relativeLuminance } from './colorMath';
import { customPalette, type CustomTheme } from './customTheme';

export const OMARCHY_THEME_EVENT = 'verenu:omarchy-theme-changed';

export type OmarchyTheme = {
  name: string;
  mode: 'dark' | 'light';
  colors: Record<string, string>;
  customText?: boolean;
};

const OMARCHY_PROPERTIES = [
  '--paper', '--paper-2', '--paper-3',
  '--amber-50', '--amber-100', '--amber-200',
  '--sidebar-bg', '--bg-elev',
  '--ink', '--ink-strong', '--ink-soft', '--ink-mute', '--ink-faint',
  '--arm-200', '--arm-300', '--arm-400', '--arm-500', '--arm-600',
  '--arm-700', '--arm-800', '--arm-900', '--arm-950',
  '--line', '--line-soft', '--line-strong',
  '--control-hover', '--control-active',
  '--accent-theme-default', '--voice-theme-default',
  '--danger', '--danger-bg', '--danger-line',
  '--success', '--success-bg', '--success-line',
  '--warning', '--warning-bg', '--warning-line',
  '--overlay', '--shadow-elev', '--shadow-popover', '--shadow-card', '--shadow-control',
  '--pill-bg', '--pill-fg', '--pill-bar', '--pill-muted-strong', '--pill-line', '--pill-hover',
] as const;

const STATUS_SOURCES = {
  danger: ['bright_red', 'red'],
  success: ['bright_green', 'green'],
  warning: ['bright_yellow', 'yellow', 'orange'],
} as const;

const MIN_STATUS_CHROMA = 48;
const STATUS_WASH = 0.12;
/** Same values as theme.css, used when a palette has no vivid color of its own for a status. */
const STOCK_STATUS = {
  light: { danger: '#b91c1c', success: '#3f7d47', warning: '#a85a08' },
  dark: { danger: '#ff8f80', success: '#a7d39b', warning: '#f2aa63' },
} as const;
const STOCK_VOICE = { light: '#3a62d8', dark: '#8fa9ff' } as const;

function chroma(hex: string): number {
  const values = channels(hex);
  return Math.max(...values) - Math.min(...values);
}

function vividColor(colors: Record<string, string>, names: readonly string[]): string | null {
  return names
    .map((name) => normalizeAccentColor(colors[name])?.toLowerCase())
    .filter((hex): hex is string => !!hex && chroma(hex) >= MIN_STATUS_CHROMA)
    .sort((a, b) => chroma(b) - chroma(a))[0] ?? null;
}

export function isOmarchyTheme(value: unknown): value is OmarchyTheme {
  if (!value || typeof value !== 'object') return false;
  const theme = value as Partial<OmarchyTheme>;
  return (
    (theme.mode === 'dark' || theme.mode === 'light')
    && !!theme.colors
    && !!normalizeAccentColor(theme.colors.background)
    && !!normalizeAccentColor(theme.colors.foreground)
  );
}

export function applyOmarchyPalette(root: TokenTarget, theme: OmarchyTheme | null): void {
  skipColorTransitions(root);
  if (!isOmarchyTheme(theme)) {
    for (const property of OMARCHY_PROPERTIES) root.style.removeProperty(property);
    return;
  }
  const c = theme.colors;
  const dark = theme.mode === 'dark';
  const hex = (value: string | undefined) => normalizeAccentColor(value)?.toLowerCase() ?? null;
  const bg = hex(c.background)!;
  const fg = hex(c.foreground)!;
  const edge = dark ? '#ffffff' : '#000000';

  // The page is the lit surface: the sidebar is darker than it, cards and menus are lighter. Some Omarchy themes
  // name these the other way around, so theirs are used only when they fit. A color someone typed always is.
  const own = (value: string | undefined, fits: (luminance: number, page: number) => boolean) => {
    const color = hex(value);
    if (!color || color === bg) return null;
    return theme.customText || fits(relativeLuminance(color), relativeLuminance(bg)) ? color : null;
  };
  const sidebar = own(c.dark_background, (value, page) => value < page) ?? (dark ? mixHex(bg, '#000000', 0.24) : mixHex(bg, fg, 0.035));
  const elevated = own(c.lighter_background, (value, page) => value > page) ?? (dark ? mixHex(bg, '#ffffff', 0.045) : mixHex(bg, '#ffffff', 0.7));
  const surfaces = [bg, sidebar, elevated];

  // Omarchy text is neutral. A typed text color is kept for body text, and only moves if a role would be unreadable.
  const text = theme.customText ? fg : dark ? '#f4f4f4' : '#141414';
  const ink = readableOn(text, surfaces, COMFORTABLE, edge);
  const toneBase = theme.customText ? bg : dark ? '#000000' : '#ffffff';
  const tone = (amount: number, minimum: number) => readableOn(mixHex(toneBase, ink, amount), surfaces, minimum, ink);
  const soft = tone(0.82, 6);
  const mute = tone(0.6, READABLE);
  const faint = tone(0.46, VISIBLE);
  const mix = (amount: number) => mixHex(bg, ink, amount);
  // Rows are drawn on the page and on the sidebar. In a light theme the darker of the two decides, or one would hide them.
  const under = !dark && relativeLuminance(sidebar) < relativeLuminance(bg) ? sidebar : bg;
  const control = (amount: number) => mixHex(under, ink, amount);
  // Lines are drawn on the page and on cards. Mix them from whichever is closer to the text, or one would hide them.
  const card = mixHex(bg, elevated, 0.6);
  const distance = (color: string) => Math.abs(relativeLuminance(color) - relativeLuminance(ink));
  const line = (amount: number) => mixHex(distance(card) < distance(bg) ? card : bg, ink, amount);
  const alpha = (amount: number) => `color-mix(in srgb, ${ink} ${amount}%, transparent)`;
  const shade = (amount: number) => `color-mix(in srgb, ${dark ? '#000000' : ink} ${amount}%, transparent)`;

  const palette: Partial<Record<(typeof OMARCHY_PROPERTIES)[number], string>> = {
    '--paper': bg,
    '--paper-2': mix(0.04),
    '--paper-3': mix(0.08),
    '--amber-50': bg,
    '--amber-100': mix(0.04),
    '--amber-200': mix(0.08),
    '--sidebar-bg': sidebar,
    '--bg-elev': elevated,
    '--ink': ink,
    '--ink-strong': mixHex(edge, ink, 0.85),
    '--ink-soft': soft,
    '--ink-mute': mute,
    '--ink-faint': faint,
    '--arm-200': mix(0.11),
    '--arm-300': mix(0.19),
    '--arm-400': faint,
    '--arm-500': mute,
    '--arm-600': tone(0.72, READABLE),
    '--arm-700': soft,
    '--arm-800': ink,
    '--arm-900': ink,
    '--arm-950': dark ? (hex(c.darker_background) ?? sidebar) : mixHex('#000000', ink, 0.45),
    '--line': line(0.11),
    '--line-soft': line(0.07),
    '--line-strong': line(0.19),
    '--control-hover': control(0.06),
    '--control-active': control(0.1),
    '--accent-theme-default': paletteAccent(theme) ?? ink,
    '--voice-theme-default': hex(c.voice) ?? (hex(c.accent) ? undefined : STOCK_VOICE[theme.mode]),
    ...statusTokens(theme, bg, edge),
    '--overlay': shade(dark ? 62 : 32),
    '--shadow-elev': `0 24px 64px -16px ${shade(dark ? 60 : 24)}, 0 2px 8px ${shade(dark ? 30 : 6)}`,
    '--shadow-popover': `0 10px 28px -6px ${shade(dark ? 50 : 18)}, 0 1px 3px ${shade(dark ? 30 : 8)}`,
    '--shadow-card': dark ? 'none' : `0 1px 2px ${shade(4)}`,
    '--shadow-control': `0 1px 1.5px ${shade(dark ? 30 : 7)}`,
    '--pill-bg': sidebar,
    '--pill-fg': ink,
    '--pill-bar': ink,
    '--pill-muted-strong': alpha(85),
    '--pill-line': alpha(24),
    '--pill-hover': alpha(14),
  };
  for (const property of OMARCHY_PROPERTIES) {
    const value = palette[property];
    if (value) root.style.setProperty(property, value);
    else root.style.removeProperty(property);
  }
}

type StatusToken = '--danger' | '--danger-bg' | '--danger-line'
  | '--success' | '--success-bg' | '--success-line'
  | '--warning' | '--warning-bg' | '--warning-line';

function statusTokens(theme: OmarchyTheme, background: string, edge: string): Record<StatusToken, string> {
  const tokens = {} as Record<StatusToken, string>;
  for (const status of ['danger', 'success', 'warning'] as const) {
    const base = vividColor(theme.colors, STATUS_SOURCES[status]) ?? STOCK_STATUS[theme.mode][status];
    const color = readableOnWash(base, background, STATUS_WASH, edge);
    tokens[`--${status}`] = color;
    tokens[`--${status}-bg`] = mixHex(background, color, STATUS_WASH);
    tokens[`--${status}-line`] = mixHex(background, color, 0.36);
  }
  return tokens;
}

export function resolvePalette(
  mode: string,
  omarchy: OmarchyTheme | null,
  custom: CustomTheme | null,
): OmarchyTheme | null {
  if (mode === 'omarchy' || mode === 'system') return omarchy;
  if (mode === 'custom') return customPalette(custom);
  return null;
}

/** A palette's own accent. A custom theme without one uses its text color, made readable like the text itself. */
function paletteAccent(palette: OmarchyTheme): string | null {
  const accent = normalizeAccentColor(palette.colors.accent)?.toLowerCase();
  if (accent) return accent;
  const text = normalizeAccentColor(palette.colors.foreground);
  const background = normalizeAccentColor(palette.colors.background);
  if (!palette.customText || !text || !background) return null;
  return readableOn(text, [background], READABLE, palette.mode === 'dark' ? '#ffffff' : '#000000').toLowerCase();
}

export function effectiveAccent(accentColor: string | null, palette: OmarchyTheme | null): string | null {
  if (!palette) return accentColor;
  if (accentColor && !isAdaptiveDefaultAccent(accentColor)) return accentColor;
  return normalizeAccentColor(paletteAccent(palette)) ?? accentColor;
}
