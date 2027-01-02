import { ACCENT_PRESETS, isAdaptiveDefaultAccent, normalizeAccentColor } from '../accentTheme';
import { resolvePalette } from '../omarchyTheme';
import { isAndroid } from '../platform';
import { appStore } from '../stores.svelte';

export function isNightlyBuild(version: string): boolean {
  return /-nightly(\.|$)/i.test(version);
}

const DEFAULT_COLOR = ACCENT_PRESETS[0].value;

export function nightlyArtColor(accent: string | null): string | null {
  const color = normalizeAccentColor(accent);
  if (!color || isAdaptiveDefaultAccent(color)) return DEFAULT_COLOR;
  return ACCENT_PRESETS.some((preset) => preset.value === color) ? color : null;
}

export type NightlyArtBlock = 'theme' | 'omarchy' | 'accent' | null;

export function nightlyArtBlock(): NightlyArtBlock {
  if (appStore.appearanceMode === 'custom') return 'theme';
  if (resolvePalette(appStore.appearanceMode, appStore.omarchyTheme, appStore.customTheme)) return 'omarchy';
  return nightlyArtColor(appStore.accentColor) ? null : 'accent';
}

const canDraw = typeof CSS === 'undefined' || !CSS.supports || CSS.supports('color', 'oklch(from red l c h)');

export function nightlyArtOffered(): boolean {
  return !isAndroid && canDraw && isNightlyBuild(appStore.appVersion);
}

export function activeNightlyArt(): string | null {
  if (!nightlyArtOffered() || !appStore.nightlyArtEnabled || nightlyArtBlock()) return null;
  return nightlyArtColor(appStore.accentColor);
}
