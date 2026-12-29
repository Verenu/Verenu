import { ACCENT_PRESETS, isAdaptiveDefaultAccent, normalizeAccentColor } from '../accentTheme';
import { resolvePalette } from '../omarchyTheme';
import { isAndroid } from '../platform';
import { appStore } from '../stores.svelte';

/** Only an installed nightly has the picture. Beta updates can also be on in a stable or beta version. */
export function isNightlyBuild(version: string): boolean {
  return /-nightly(\.|$)/i.test(version);
}

/** The night is blue when no accent is chosen. */
const DEFAULT_COLOR = ACCENT_PRESETS[0].value;

/** The color to draw the picture in, or null for an accent it has not been drawn for. */
export function nightlyArtColor(accent: string | null): string | null {
  const color = normalizeAccentColor(accent);
  if (!color || isAdaptiveDefaultAccent(color)) return DEFAULT_COLOR;
  return ACCENT_PRESETS.some((preset) => preset.value === color) ? color : null;
}

export type NightlyArtBlock = 'theme' | 'omarchy' | 'accent' | null;

/** What about the current look rules the picture out. A theme brings its own colors, which it cannot match. */
export function nightlyArtBlock(): NightlyArtBlock {
  if (appStore.appearanceMode === 'custom') return 'theme';
  if (resolvePalette(appStore.appearanceMode, appStore.omarchyTheme, appStore.customTheme)) return 'omarchy';
  return nightlyArtColor(appStore.accentColor) ? null : 'accent';
}

/** Its colors are worked out from the accent in CSS, which the web view of an old macOS cannot do. */
const canDraw = typeof CSS === 'undefined' || !CSS.supports || CSS.supports('color', 'oklch(from red l c h)');

/** Whether this version has the picture at all, and so its switch in Settings. */
export function nightlyArtOffered(): boolean {
  return !isAndroid && canDraw && isNightlyBuild(appStore.appVersion);
}

/** The color to draw it in now, or null while it is off. */
export function activeNightlyArt(): string | null {
  if (!nightlyArtOffered() || !appStore.nightlyArtEnabled || nightlyArtBlock()) return null;
  return nightlyArtColor(appStore.accentColor);
}
