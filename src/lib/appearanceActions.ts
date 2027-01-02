import { emit, invoke } from './tauri';
import { appStore } from './stores';
import { type AppearanceMode } from './settings';
import { ACCENT_CHANGE_EVENT, isAdaptiveDefaultAccent, isPlainInk, normalizeAccentColor } from './accentTheme';
import {
  CUSTOM_THEME_CHANGE_EVENT,
  defaultCustomTheme,
  themeColors,
  normalizeCustomTheme,
  type CustomTheme,
} from './customTheme';
import { resolvePalette } from './omarchyTheme';

const APPEARANCE_MODE_CHANGE_EVENT = 'verenu:appearance-mode-changed';

export type AppearanceSnapshot = {
  mode: AppearanceMode;
  customTheme: CustomTheme | null;
  accent: string | null;
  themeId: string | null;
};

export function broadcastAppearance(mode: AppearanceMode, theme: CustomTheme | null, accent: string | null) {
  const send = (event: string, payload: unknown) => {
    void emit(event, payload).catch((err) => console.warn(`broadcast ${event} failed:`, err));
  };
  send(CUSTOM_THEME_CHANGE_EVENT, theme);
  send(ACCENT_CHANGE_EVENT, accent);
  send(APPEARANCE_MODE_CHANGE_EVENT, mode);
}

export function snapshotAppearance(): AppearanceSnapshot {
  return {
    mode: appStore.appearanceMode,
    customTheme: appStore.customTheme,
    accent: appStore.accentColor,
    themeId: appStore.activeThemeId,
  };
}

function showLook(look: AppearanceSnapshot) {
  appStore.appearanceMode = look.mode;
  appStore.customTheme = look.customTheme;
  appStore.accentColor = look.accent;
  appStore.activeThemeId = look.themeId;
}

function refreshFromStorage() {
  window.dispatchEvent(new Event('verenu:refresh-agent-appearance'));
}

export async function readStoredLook() {
  const [appearance_mode, accent_color, custom_theme, custom_themes] = await Promise.all([
    invoke('get_setting', { key: 'appearance_mode' }),
    invoke('get_setting', { key: 'accent_color' }),
    invoke('get_setting', { key: 'custom_theme' }),
    invoke('get_setting', { key: 'custom_themes' }),
  ]);
  return { appearance_mode, accent_color, custom_theme, custom_themes };
}

function matchesStored(stored: Awaited<ReturnType<typeof readStoredLook>>, look: AppearanceSnapshot) {
  return (stored.appearance_mode ?? 'system') === look.mode
    && normalizeAccentColor(stored.accent_color) === look.accent
    && JSON.stringify(normalizeCustomTheme(stored.custom_theme)) === JSON.stringify(look.customTheme);
}

let saving: Promise<boolean> | null = null;
/** The newest look asked for. Looks clicked past while a save runs are never written. */
let wanted: AppearanceSnapshot | null = null;
let shownVersion = 0;

/**
 * Show a look right away, then store it. Resolves to false when it could not be stored, with the last stored
 * look back on screen. An outside change made meanwhile wins.
 */
export function applyLook(look: AppearanceSnapshot, from: AppearanceSnapshot = snapshotAppearance()): Promise<boolean> {
  // Without a theme, black and white are the standard look, which turns over between light and dark.
  const themed = resolvePalette(look.mode, appStore.omarchyTheme, look.customTheme) !== null;
  const next = { ...look, accent: (themed ? isAdaptiveDefaultAccent : isPlainInk)(look.accent) ? null : look.accent };
  shownVersion = ++appStore.appearanceChangeVersion;
  wanted = next;
  if (!saving) {
    appStore.appearanceSaving = true;
    // Starts reading storage before the new look is shown below.
    saving = saveWanted(from);
  }
  showLook(next);
  return saving;
}

/** Resolves once no look is being stored, so an editor can start from what is saved. */
export async function appearanceSettled(): Promise<void> {
  await saving;
}

async function saveWanted(from: AppearanceSnapshot): Promise<boolean> {
  let stored = from;
  try {
    while (wanted) {
      const look = wanted;
      const expected = await readStoredLook();
      if (shownVersion !== appStore.appearanceChangeVersion || !matchesStored(expected, stored)) {
        throw new Error('Appearance changed elsewhere');
      }
      await invoke('save_model_settings_if_unchanged', {
        expected,
        values: { ...expected, appearance_mode: look.mode, accent_color: look.accent, custom_theme: look.customTheme },
      });
      if (shownVersion !== appStore.appearanceChangeVersion) {
        refreshFromStorage();
        return true;
      }
      broadcastAppearance(look.mode, look.customTheme, look.accent);
      stored = look;
      if (wanted === look) wanted = null;
    }
    return true;
  } catch (err) {
    console.error('save appearance failed:', err);
    if (shownVersion === appStore.appearanceChangeVersion) showLook(stored);
    refreshFromStorage();
    return false;
  } finally {
    // In the same step as the last check of `wanted`, so a look asked for next starts its own save.
    saving = null;
    wanted = null;
    appStore.appearanceSaving = false;
  }
}

export function setAppearanceMode(mode: AppearanceMode): Promise<boolean> {
  const look = snapshotAppearance();
  const customTheme = mode === 'custom' && !look.customTheme
    ? defaultCustomTheme(document.documentElement.dataset.theme === 'dark')
    : look.customTheme;
  return applyLook({ ...look, mode, customTheme });
}

export function persistAccentColor(color: string | null): Promise<boolean> {
  return applyLook({ ...snapshotAppearance(), accent: color });
}

export function applyPalette(
  palette: CustomTheme,
  options: { accent?: string | null; themeId?: string | null; from?: AppearanceSnapshot } = {},
): Promise<boolean> {
  const from = options.from ?? snapshotAppearance();
  return applyLook({
    mode: 'custom',
    customTheme: themeColors(palette),
    accent: options.accent === undefined ? from.accent : options.accent,
    themeId: options.themeId ?? null,
  }, from);
}

export async function withAppearanceLock<T>(task: () => Promise<T>): Promise<T | undefined> {
  if (appStore.appearanceSaving) return undefined;
  appStore.appearanceChangeVersion++;
  appStore.appearanceSaving = true;
  try {
    return await task();
  } finally {
    appStore.appearanceSaving = false;
  }
}
