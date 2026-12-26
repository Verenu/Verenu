import { normalizeAccentColor, relativeLuminance } from './accentTheme';
import type { OmarchyTheme } from './omarchyTheme';

export const CUSTOM_THEME_CHANGE_EVENT = 'verenu:custom-theme-changed';

export type CustomTheme = {
  background: string;
  foreground: string;
  sidebar?: string | null;
  surface?: string | null;
};

export type CustomThemeField = 'background' | 'foreground' | 'sidebar' | 'surface';

export const CUSTOM_THEME_FIELDS: { id: CustomThemeField; label: string; optional: boolean }[] = [
  { id: 'background', label: 'Background', optional: false },
  { id: 'foreground', label: 'Text', optional: false },
  { id: 'sidebar', label: 'Sidebar', optional: true },
  { id: 'surface', label: 'Surface', optional: true },
];

/** `voice` is the palette's own hue for live and measured things. See docs/colors.md. */
export const CUSTOM_THEME_PRESETS: { label: string; voice: string; theme: CustomTheme }[] = [
  { label: 'Catppuccin Mocha', voice: '#89B4FA', theme: { background: '#1E1E2E', foreground: '#CDD6F4', sidebar: '#181825', surface: '#313244' } },
  { label: 'Tokyo Night', voice: '#7AA2F7', theme: { background: '#1A1B26', foreground: '#C0CAF5', sidebar: '#16161E', surface: '#24283B' } },
  { label: 'Nord', voice: '#88C0D0', theme: { background: '#2E3440', foreground: '#D8DEE9', sidebar: '#272C36', surface: '#3B4252' } },
  { label: 'Gruvbox Dark', voice: '#83A598', theme: { background: '#282828', foreground: '#EBDBB2', sidebar: '#1D2021', surface: '#3C3836' } },
  { label: 'Catppuccin Latte', voice: '#1E66F5', theme: { background: '#EFF1F5', foreground: '#4C4F69', sidebar: '#E6E9EF', surface: '#FFFFFF' } },
  { label: 'Solarized Light', voice: '#268BD2', theme: { background: '#FDF6E3', foreground: '#586E75', sidebar: '#EEE8D5', surface: '#FFFBF0' } },
  { label: 'Dracula', voice: '#BD93F9', theme: { background: '#282A36', foreground: '#F8F8F2', sidebar: '#21222C', surface: '#343746' } },
  { label: 'Rosé Pine', voice: '#C4A7E7', theme: { background: '#191724', foreground: '#E0DEF4', sidebar: '#16141F', surface: '#1F1D2E' } },
  { label: 'Everforest', voice: '#7FBBB3', theme: { background: '#2D353B', foreground: '#D3C6AA', sidebar: '#272E33', surface: '#343F44' } },
  { label: 'Kanagawa', voice: '#7E9CD8', theme: { background: '#1F1F28', foreground: '#DCD7BA', sidebar: '#16161D', surface: '#2A2A37' } },
  { label: 'Rosé Pine Dawn', voice: '#907AA9', theme: { background: '#FAF4ED', foreground: '#575279', sidebar: '#F2E9E1', surface: '#FFFAF3' } },
  { label: 'One Dark', voice: '#61AFEF', theme: { background: '#282C34', foreground: '#ABB2BF', sidebar: '#21252B', surface: '#2C313A' } },
  { label: 'Gruvbox Light', voice: '#076678', theme: { background: '#FBF1C7', foreground: '#3C3836', sidebar: '#F2E5BC', surface: '#FFF8DA' } },
  { label: 'GitHub Light', voice: '#0969DA', theme: { background: '#FFFFFF', foreground: '#1F2328', sidebar: '#F6F8FA', surface: '#FFFFFF' } },
  { label: 'Paper', voice: '#3A62D8', theme: { background: '#F6F5F1', foreground: '#2B2A27', sidebar: '#EFEDE7', surface: '#FFFFFF' } },
];

export function normalizeCustomTheme(value: unknown): CustomTheme | null {
  if (!value || typeof value !== 'object') return null;
  const raw = value as Record<string, unknown>;
  const background = normalizeAccentColor(raw.background);
  const foreground = normalizeAccentColor(raw.foreground);
  if (!background || !foreground) return null;
  return {
    background,
    foreground,
    sidebar: normalizeAccentColor(raw.sidebar),
    surface: normalizeAccentColor(raw.surface),
  };
}

export function isDarkColor(hex: string): boolean {
  return relativeLuminance(hex) <= 0.4;
}

export function deriveForeground(background: string): string {
  return isDarkColor(background) ? '#E8E8E8' : '#1A1A1A';
}

export function hasPaletteOverrides(theme: CustomTheme): boolean {
  const background = normalizeAccentColor(theme.background);
  const foreground = normalizeAccentColor(theme.foreground);
  if (theme.sidebar || theme.surface) return true;
  return !background || !foreground || foreground.toLowerCase() !== deriveForeground(background).toLowerCase();
}

export function defaultCustomTheme(dark: boolean): CustomTheme {
  const { background, foreground } = (dark ? CUSTOM_THEME_PRESETS[0] : CUSTOM_THEME_PRESETS[4]).theme;
  return { background, foreground, sidebar: null, surface: null };
}

export function basicThemePalette(dark: boolean): CustomTheme {
  const { background } = (dark ? CUSTOM_THEME_PRESETS[0] : CUSTOM_THEME_PRESETS[4]).theme;
  return { background, foreground: deriveForeground(background), sidebar: null, surface: null };
}

export function customPalette(custom: CustomTheme | null): OmarchyTheme | null {
  const theme = normalizeCustomTheme(custom);
  if (!theme) return null;
  const colors: Record<string, string> = {
    background: theme.background.toLowerCase(),
    foreground: theme.foreground.toLowerCase(),
  };
  if (theme.sidebar) colors.dark_background = theme.sidebar.toLowerCase();
  if (theme.surface) colors.lighter_background = theme.surface.toLowerCase();
  // Matched by background, so a customized copy of a built-in theme keeps its hue.
  const voice = CUSTOM_THEME_PRESETS.find((preset) => preset.theme.background === theme.background)?.voice;
  if (voice) colors.voice = voice.toLowerCase();
  return { name: 'custom', mode: isDarkColor(theme.background) ? 'dark' : 'light', colors, customText: true };
}

export type SavedTheme = {
  id: string;
  name: string;
  palette: CustomTheme;
  accent: string | null;
};

export const MAX_SAVED_THEMES = 24;
export const THEME_NAME_MAX = 40;
const THEME_ID = /^[A-Za-z0-9_-]{1,64}$/;

export function newThemeId(): string {
  const random = globalThis.crypto?.randomUUID?.().replace(/-/g, '').slice(0, 12)
    ?? Math.random().toString(36).slice(2, 14);
  return `t-${random}`;
}

export function normalizeSavedThemes(value: unknown): SavedTheme[] {
  if (!Array.isArray(value)) return [];
  const seen = new Set<string>();
  const themes: SavedTheme[] = [];
  for (const item of value) {
    const raw = (item && typeof item === 'object' ? item : {}) as Record<string, unknown>;
    const palette = normalizeCustomTheme(raw.palette);
    const id = typeof raw.id === 'string' ? raw.id : '';
    const name = typeof raw.name === 'string' ? raw.name.trim().slice(0, THEME_NAME_MAX) : '';
    if (!palette || !THEME_ID.test(id) || !name || seen.has(id)) continue;
    seen.add(id);
    themes.push({ id, name, palette, accent: normalizeAccentColor(raw.accent) });
    if (themes.length >= MAX_SAVED_THEMES) break;
  }
  return themes;
}

export function themeColors(theme: CustomTheme): CustomTheme {
  return {
    background: theme.background,
    foreground: theme.foreground,
    sidebar: theme.sidebar ?? null,
    surface: theme.surface ?? null,
  };
}

export function sameThemeColors(a: CustomTheme | null | undefined, b: CustomTheme | null | undefined): boolean {
  if (!a || !b) return false;
  return CUSTOM_THEME_FIELDS.every(({ id }) =>
    (normalizeAccentColor(a[id])?.toLowerCase() ?? null) === (normalizeAccentColor(b[id])?.toLowerCase() ?? null));
}

export function validateThemeName(name: string, themes: SavedTheme[], selfId: string | null): string | null {
  const trimmed = name.trim();
  if (!trimmed) return 'Give the theme a name.';
  if (trimmed.length > THEME_NAME_MAX) return `Use ${THEME_NAME_MAX} characters or fewer.`;
  const taken = themes.some((t) => t.id !== selfId && t.name.toLowerCase() === trimmed.toLowerCase());
  return taken ? 'A theme with that name already exists.' : null;
}

export function upsertSavedTheme(themes: SavedTheme[], theme: SavedTheme): SavedTheme[] {
  return themes.some((t) => t.id === theme.id)
    ? themes.map((t) => (t.id === theme.id ? theme : t))
    : [...themes, theme];
}

export function uniqueThemeName(base: string, themes: SavedTheme[]): string {
  const root = base.trim().slice(0, THEME_NAME_MAX - 3) || 'Custom theme';
  const used = new Set(themes.map((t) => t.name.toLowerCase()));
  if (!used.has(root.toLowerCase())) return root;
  for (let n = 2; n < 100; n += 1) {
    const candidate = `${root} ${n}`;
    if (!used.has(candidate.toLowerCase())) return candidate;
  }
  return root;
}

export function findActiveSavedTheme(
  themes: SavedTheme[],
  active: CustomTheme | null,
  hintId: string | null,
): SavedTheme | null {
  if (!active) return null;
  const matches = themes.filter((t) => sameThemeColors(t.palette, active));
  return matches.find((t) => t.id === hintId) ?? matches[0] ?? null;
}

export function previewColors(theme: CustomTheme): { background: string; foreground: string; sidebar: string; surface: string } {
  const background = normalizeAccentColor(theme.background) ?? '#FFFFFF';
  const foreground = normalizeAccentColor(theme.foreground) ?? '#000000';
  return {
    background,
    foreground,
    sidebar: normalizeAccentColor(theme.sidebar) ?? `color-mix(in srgb, ${foreground} 2%, ${background})`,
    surface: normalizeAccentColor(theme.surface) ?? `color-mix(in srgb, ${foreground} 5%, ${background})`,
  };
}

export const STOCK_PREVIEWS = {
  light: { background: '#FBFAF9', foreground: '#141312', sidebar: '#F4F3F1', surface: '#FFFFFF' },
  dark: { background: '#151413', foreground: '#F4F3F0', sidebar: '#0F0E0D', surface: '#1E1D1C' },
} as const;
