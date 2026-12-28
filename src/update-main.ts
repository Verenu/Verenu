import { mount } from 'svelte';
import UpdateApp from './UpdateApp.svelte';
import { applyAccentTheme, normalizeAccentColor } from './lib/accentTheme';
import { normalizeCustomTheme } from './lib/customTheme';
import { disableBrowserContextMenu } from './lib/disable-context-menu';
import { applyInterfaceFont, normalizeInterfaceFont } from './lib/interfaceFont';
import { applyOmarchyPalette, effectiveAccent, isOmarchyTheme, resolvePalette } from './lib/omarchyTheme';
import type { AppearanceMode } from './lib/settings';
import { invoke } from './lib/tauri';
import './theme.css';
import './ui.css';

disableBrowserContextMenu();

const MODES: readonly unknown[] = ['system', 'light', 'dark', 'omarchy', 'custom'];
const systemTheme = () => (window.matchMedia?.('(prefers-color-scheme: dark)').matches ? 'dark' : 'light');
const setting = (key: string) => invoke<unknown>('get_setting', { key }).catch(() => null);

/** The page has no settings of its own, so it reads the look once and keeps it. */
async function applyLook() {
  const root = document.documentElement;
  root.dataset.theme = systemTheme();
  const [savedMode, accent, custom, font, omarchy] = await Promise.all([
    setting('appearance_mode'), setting('accent_color'), setting('custom_theme'), setting('interface_font'),
    invoke<unknown>('get_omarchy_theme').catch(() => null),
  ]);
  const mode = (MODES.includes(savedMode) ? savedMode : 'system') as AppearanceMode;
  const palette = resolvePalette(mode, isOmarchyTheme(omarchy) ? omarchy : null, normalizeCustomTheme(custom));
  root.dataset.theme = mode === 'light' || mode === 'dark' ? mode : (palette?.mode ?? systemTheme());
  applyOmarchyPalette(root, palette);
  applyAccentTheme(root, effectiveAccent(normalizeAccentColor(accent), palette), { animate: false });
  applyInterfaceFont(root, normalizeInterfaceFont(font));
}

void applyLook()
  .catch((error) => console.error('Could not apply the theme:', error))
  .finally(() => mount(UpdateApp, { target: document.getElementById('update-root')! }));
