<script lang="ts">
  import { fly } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import { isAndroid, isLinux, isMac } from '../../platform';
  import { appStore } from '../../stores';
  import { MOTION_MS, MOTION_PX, motionMs, motionPx } from '../../motion';
  import { saveSetting, type AppearanceMode, type InterfaceFont } from '../../settings';
  import {
    CUSTOM_THEME_PRESETS,
    basicThemePalette,
    customPalette,
    findActiveSavedTheme,
    isDarkColor,
    paletteFromBackground,
    sameThemeColors,
    type CustomTheme,
    type SavedTheme,
  } from '../../customTheme';
  import { applyLook, appearanceSettled, snapshotAppearance, type AppearanceSnapshot } from '../../appearanceActions';
  import { effectiveAccent, resolvePalette } from '../../omarchyTheme';
  import { guardThemeEditor, openThemeEditor, themeEditor } from '../../themeEditor.svelte';
  import { DEFAULT_INTERFACE_FONT, INTERFACE_FONT_OPTIONS, applyInterfaceFont, normalizeInterfaceFont } from '../../interfaceFont';
  import { radioKeydown } from '../../radioKeys';
  import type { ScopedLook } from '../../themeScope';
  import { invoke } from '../../tauri';
  import Group from '../Group.svelte';
  import Icon from '../Icon.svelte';
  import Row from '../Row.svelte';
  import Segmented from '../Segmented.svelte';
  import AccentSwatches from './AccentSwatches.svelte';
  import type { MiniatureScreen } from './AppMiniature.svelte';
  import PillEdgePicker from './PillEdgePicker.svelte';
  import ThemePreview from './ThemePreview.svelte';

  type Theme = { key: string; name: string; palette: CustomTheme; accent: string | null; saved: SavedTheme | null };
  type Change = { label: string; look: AppearanceSnapshot; font: InterfaceFont };

  const modes: { id: AppearanceMode; label: string; detail: string }[] = $derived([
    { id: 'system', label: 'System', detail: isMac ? 'Follows macOS' : isAndroid ? 'Follows Android' : isLinux ? 'Follows your desktop' : 'Follows Windows' },
    { id: 'light', label: 'Light', detail: 'Always light' },
    { id: 'dark', label: 'Dark', detail: 'Always dark' },
    ...(isLinux && !isAndroid && appStore.appearanceMode === 'omarchy'
      ? [{ id: 'omarchy' as const, label: 'Omarchy', detail: 'Follows your Omarchy theme' }]
      : []),
  ]);
  const screens: { value: MiniatureScreen; label: string }[] = [
    { value: 'home', label: 'Home' },
    { value: 'insights', label: 'Insights' },
    { value: 'settings', label: 'Settings' },
  ];

  const ACCENT_CHANGE = 'Changed the accent color';
  const SAVE_FAILED = 'Could not save that. Your previous look is back.';

  let screen = $state<MiniatureScreen>('home');
  let accentChangedAt = 0;
  let error = $state('');
  let fontSaving = $state(false);
  let resetting = $state(false);
  let changes = $state.raw<Change[]>([]);
  const lastChange = $derived(changes[changes.length - 1] ?? null);
  const busy = $derived(themeEditor.saving || resetting);

  // ---------- What is in use ----------

  const customMode = $derived(appStore.appearanceMode === 'custom');
  const activeSaved = $derived(customMode ? findActiveSavedTheme(appStore.savedThemes, appStore.customTheme, appStore.activeThemeId) : null);
  const activePreset = $derived(
    customMode && !activeSaved ? CUSTOM_THEME_PRESETS.find((preset) => sameThemeColors(preset.theme, appStore.customTheme)) ?? null : null,
  );
  const unsavedColors = $derived(customMode && !activeSaved && !activePreset && !themeEditor.open ? appStore.customTheme : null);
  const activeMode = $derived(modes.find((mode) => mode.id === appStore.appearanceMode) ?? null);
  const lookName = $derived(
    themeEditor.open ? themeEditor.draft.name.trim() || 'New theme'
      : activeMode?.label ?? activeSaved?.name ?? activePreset?.label ?? 'Custom colors',
  );
  const lookDetail = $derived(
    themeEditor.open ? 'Not saved yet' : activeMode?.detail ?? (activeSaved ? 'Your theme' : activePreset ? 'Theme' : 'Not saved as a theme'),
  );
  const isDefaultLook = $derived(
    appStore.appearanceMode === 'system' && appStore.accentColor === null && appStore.interfaceFont === DEFAULT_INTERFACE_FONT,
  );
  const currentPalette = $derived(resolvePalette(appStore.appearanceMode, appStore.omarchyTheme, appStore.customTheme));
  const themeDefaultAccent = $derived.by(() => {
    if (currentPalette) return effectiveAccent(null, currentPalette) ?? (currentPalette.mode === 'dark' ? '#FFFFFF' : '#000000');
    const dark = appStore.appearanceMode === 'dark'
      || (appStore.appearanceMode === 'system' && window.matchMedia?.('(prefers-color-scheme: dark)').matches);
    return dark ? '#FFFFFF' : '#000000';
  });

  /** A saved theme's own accent stays with that theme. One chosen on this page is kept across themes. */
  const carriedAccent = $derived(activeSaved?.accent && activeSaved.accent === appStore.accentColor ? null : appStore.accentColor);

  // ---------- What there is to choose ----------

  const themes: Theme[] = $derived([
    ...appStore.savedThemes.map((theme) => ({ key: theme.id, name: theme.name, palette: theme.palette, accent: theme.accent, saved: theme })),
    ...(unsavedColors ? [{ key: 'unsaved', name: 'Custom colors', palette: unsavedColors, accent: appStore.accentColor, saved: null }] : []),
  ]);
  const builtIn: Theme[] = $derived(
    CUSTOM_THEME_PRESETS.map((preset) => ({ key: `preset:${preset.label}`, name: preset.label, palette: preset.theme, accent: carriedAccent, saved: null })),
  );
  const shelves = $derived([
    { label: 'Yours', themes },
    { label: 'Dark', themes: builtIn.filter((theme) => isDarkColor(theme.palette.background)) },
    { label: 'Light', themes: builtIn.filter((theme) => !isDarkColor(theme.palette.background)) },
  ].filter((shelf) => shelf.themes.length));

  function stockLook(theme: 'light' | 'dark'): ScopedLook {
    return { theme, palette: null, accent: carriedAccent };
  }
  function modeLook(mode: AppearanceMode): ScopedLook {
    const omarchy = mode === 'system' || mode === 'omarchy' ? appStore.omarchyTheme : null;
    return omarchy ? { theme: omarchy.mode, palette: omarchy, accent: carriedAccent } : stockLook(mode === 'dark' ? 'dark' : 'light');
  }
  function themeLook(theme: Theme): ScopedLook {
    return { theme: isDarkColor(theme.palette.background) ? 'dark' : 'light', palette: customPalette(theme.palette), accent: theme.accent };
  }
  function themeSelected(theme: Theme): boolean {
    if (!customMode || themeEditor.open) return false;
    return theme.saved ? activeSaved?.id === theme.saved.id : theme.key === 'unsaved' || activePreset?.label === theme.name;
  }

  // ---------- Changing it ----------

  function record(label: string): Change {
    const change = { label, look: snapshotAppearance(), font: appStore.interfaceFont };
    changes = [...changes.slice(-19), change];
    return change;
  }

  async function changeLook(label: string, next: (from: AppearanceSnapshot) => AppearanceSnapshot) {
    error = '';
    const change = record(label);
    if (await applyLook(next(change.look))) return true;
    changes = changes.filter((item) => item !== change);
    error = SAVE_FAILED;
    return false;
  }

  function chooseMode(mode: AppearanceMode, label: string) {
    if (busy || (mode === appStore.appearanceMode && !themeEditor.open)) return;
    void guardThemeEditor(() => void changeLook(`Switched to ${label}`, (from) => ({ ...from, mode, accent: carriedAccent })));
  }

  function chooseTheme(theme: Theme) {
    if (busy || themeSelected(theme)) return;
    void guardThemeEditor(() => void changeLook(`Switched to ${theme.name}`, () => ({
      mode: 'custom', customTheme: theme.palette, accent: theme.accent, themeId: theme.saved?.id ?? null,
    })));
  }

  function chooseAccent(color: string | null) {
    if (busy || color === appStore.accentColor) return;
    // Dragging through the color picker is one change, not fifty.
    const sameDrag = lastChange?.label === ACCENT_CHANGE && Date.now() - accentChangedAt < 1200;
    accentChangedAt = Date.now();
    if (sameDrag) {
      void applyLook({ ...snapshotAppearance(), accent: color }).then((ok) => { if (!ok) error = SAVE_FAILED; });
      return;
    }
    void guardThemeEditor(() => void changeLook(ACCENT_CHANGE, (from) => ({ ...from, accent: color })));
  }

  async function editTheme(source: Parameters<typeof openThemeEditor>[0] | (() => Parameters<typeof openThemeEditor>[0])) {
    if (busy) return;
    await appearanceSettled();
    void guardThemeEditor(() => {
      changes = [];
      error = '';
      openThemeEditor(typeof source === 'function' ? source() : source);
    });
  }

  function createTheme() {
    void editTheme(() => ({
      seed: customMode && appStore.customTheme ? appStore.customTheme
        : currentPalette ? paletteFromBackground(currentPalette.colors.background.trim().toUpperCase())
          : basicThemePalette(document.documentElement.dataset.theme === 'dark'),
      name: 'My theme',
      accent: customMode ? appStore.accentColor : null,
    }));
  }

  function customize(theme: Theme) {
    void editTheme(theme.saved
      ? { theme: theme.saved }
      : { seed: theme.palette, name: theme.key === 'unsaved' ? 'My theme' : `${theme.name} copy`, accent: theme.accent });
  }

  function pickFont(font: InterfaceFont) {
    if (fontSaving || resetting || font === appStore.interfaceFont) return;
    const change = record('Changed the font');
    void saveFont(font).then((ok) => { if (!ok) changes = changes.filter((item) => item !== change); });
  }

  async function saveFont(font: InterfaceFont): Promise<boolean> {
    const previous = appStore.interfaceFont;
    fontSaving = true;
    error = '';
    const choiceVersion = ++appStore.interfaceFontChangeVersion;
    appStore.interfaceFont = font;
    applyInterfaceFont(document.documentElement, font);
    try {
      await saveSetting('interface_font', font);
    } catch (err) {
      console.error('save interface_font failed:', err);
      // An agent refresh that landed meanwhile holds the newer stored value; keep it.
      if (choiceVersion === appStore.interfaceFontChangeVersion) {
        appStore.interfaceFont = previous;
        applyInterfaceFont(document.documentElement, previous);
        error = 'Could not save the font. Your previous font was restored.';
      } else {
        error = 'Could not save the font.';
      }
      fontSaving = false;
      return false;
    }
    try {
      // Reads that started before the commit may hold the old value, and an agent may have written since,
      // so settle on what is stored now.
      const version = ++appStore.interfaceFontChangeVersion;
      const stored = normalizeInterfaceFont(await invoke('get_setting', { key: 'interface_font' }));
      if (version === appStore.interfaceFontChangeVersion) appStore.interfaceFont = stored;
    } catch (err) {
      console.error('read interface_font after save failed:', err);
    } finally {
      fontSaving = false;
    }
    return true;
  }

  function reset() {
    if (busy || fontSaving || isDefaultLook) return;
    void guardThemeEditor(async () => {
      resetting = true;
      try {
        const ok = await changeLook('Reset to the standard look', (from) => ({ ...from, mode: 'system', accent: null }));
        if (ok && appStore.interfaceFont !== DEFAULT_INTERFACE_FONT) await saveFont(DEFAULT_INTERFACE_FONT);
      } finally {
        resetting = false;
      }
    });
  }

  async function undo() {
    const change = lastChange;
    if (!change || busy || fontSaving || themeEditor.open) return;
    changes = changes.slice(0, -1);
    error = '';
    if (!changes.length) document.querySelector<HTMLElement>('.appearance-head .settings-h')?.focus({ preventScroll: true });
    if (!(await applyLook(change.look))) {
      error = 'Could not undo that. Try again.';
      return;
    }
    if (change.font !== appStore.interfaceFont) await saveFont(change.font);
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.key.toLowerCase() !== 'z' || !(event.ctrlKey || event.metaKey) || event.shiftKey || event.altKey) return;
    if (!appStore.settingsOpen || appStore.settingsSection !== 'appearance' || !changes.length) return;
    if ((event.target as HTMLElement | null)?.closest?.('input, textarea, [contenteditable]')) return;
    event.preventDefault();
    void undo();
  }

  const flyParams = $derived({ y: motionPx(MOTION_PX.panel), duration: motionMs(MOTION_MS.base), easing: cubicOut });
</script>

<svelte:window onkeydown={handleKeydown} />

{#snippet resetButton()}
  <button type="button" class="btn-ghost btn-compact" disabled={isDefaultLook} aria-disabled={busy || fontSaving} onclick={reset}>Reset look</button>
{/snippet}

<div class="appearance-head">
  <h2 class="settings-h" tabindex="-1">Appearance</h2>
  {#if !isAndroid}{@render resetButton()}{/if}
</div>

<section class="ui-card stage" aria-label="Preview">
  <ThemePreview {screen} />
  <div class="stage-foot">
    <div class="stage-name">
      <strong>{lookName}</strong>
      <span>{lookDetail}</span>
    </div>
    <Segmented value={screen} options={screens} label="Page in the preview" onchange={(next) => (screen = next)} />
  </div>
</section>

<Group title="Mode" description={customMode ? `${activeSaved?.name ?? activePreset?.label ?? 'Your own theme'} is in use. Pick a mode to leave it.` : ''} flush target="appearance-mode">
  <div class="mode-grid" style:--modes={modes.length} role="radiogroup" aria-label="Mode">
    {#each modes as mode, index (mode.id)}
      {@const checked = appStore.appearanceMode === mode.id}
      <div class="look" class:selected={checked}>
        <div class="look-picture">
          <ThemePreview cut look={modeLook(mode.id)} other={mode.id === 'system' && !appStore.omarchyTheme ? stockLook('dark') : null} />
          <span class="look-check" aria-hidden="true"><Icon name="check" size={12} stroke={3} /></span>
        </div>
        <button
          type="button"
          class="look-pick appearance-option"
          role="radio"
          aria-label={mode.label}
          aria-checked={checked}
          aria-disabled={busy}
          tabindex={checked || (!activeMode && index === 0) ? 0 : -1}
          onclick={() => chooseMode(mode.id, mode.label)}
          onkeydown={(event) => radioKeydown(event, modes, index, (next) => chooseMode(next.id, next.label))}
        >{mode.label}</button>
      </div>
    {/each}
  </div>
</Group>

<Group title="Accent and font">
  <AccentSwatches value={appStore.accentColor} fallback={themeDefaultAccent} disabled={busy} onchange={chooseAccent} />
  <Row label="Interface font" target="appearance-font" class="look-row">
    <div class="fonts" role="radiogroup" aria-label="Interface font">
      {#each INTERFACE_FONT_OPTIONS as option, index (option.id)}
        {@const checked = appStore.interfaceFont === option.id}
        <button
          type="button"
          class="font font-{option.id}"
          class:selected={checked}
          role="radio"
          aria-checked={checked}
          aria-disabled={fontSaving || resetting}
          tabindex={checked ? 0 : -1}
          onclick={() => pickFont(option.id)}
          onkeydown={(event) => radioKeydown(event, INTERFACE_FONT_OPTIONS, index, (next) => pickFont(next.id))}
        >{option.label}</button>
      {/each}
    </div>
  </Row>
</Group>
{#if isAndroid}<div class="phone-reset">{@render resetButton()}</div>{/if}

{#if !isAndroid}
  <Group title="Themes" flush target="appearance-themes">
    {#snippet actions()}
      <button type="button" class="btn-ghost btn-compact" aria-disabled={busy} onclick={createTheme}><Icon name="plus" size={14} />Create theme</button>
    {/snippet}
    {#each shelves as shelf (shelf.label)}
      <h3 class="shelf-label">{shelf.label}</h3>
      <div class="theme-grid" role="group" aria-label="{shelf.label} themes">
        {#each shelf.themes as theme (theme.key)}
          {@const selected = themeSelected(theme)}
          <div class="look" class:selected>
            <div class="look-picture">
              <ThemePreview cut later look={themeLook(theme)} />
              <span class="look-check" aria-hidden="true"><Icon name="check" size={12} stroke={3} /></span>
            </div>
            <button type="button" class="look-pick" aria-pressed={selected} aria-disabled={busy} title={theme.name} onclick={() => chooseTheme(theme)}>{theme.name}</button>
            <button
              type="button"
              class="look-edit"
              aria-disabled={busy}
              aria-label={theme.key === 'unsaved' ? 'Save custom colors as a theme' : `${theme.saved ? 'Edit' : 'Customize'} ${theme.name}`}
              title={theme.key === 'unsaved' ? 'Save as a theme' : theme.saved ? 'Edit' : 'Customize a copy'}
              onclick={() => customize(theme)}
            ><Icon name="pencil" size={14} /></button>
          </div>
        {/each}
      </div>
    {/each}
  </Group>
{/if}

{#if !isAndroid}
  <Group title="Pill position">
    <div class="pill-edge"><PillEdgePicker /></div>
  </Group>
{/if}
{#if error}
  <div class="notice" role="alert" transition:fly={flyParams}><span>{error}</span></div>
{:else if changes.length && !themeEditor.open}
  <div class="notice" transition:fly={flyParams}>
    <span role="status">{lastChange?.label}</span>
    <button type="button" class="btn-quiet btn-compact" aria-keyshortcuts="Control+Z Meta+Z" aria-disabled={busy || fontSaving} onclick={undo}><Icon name="undo" size={14} />Undo</button>
    <button type="button" class="icon-btn" aria-label="Dismiss" onclick={() => (changes = [])}><Icon name="close" size={13} /></button>
  </div>
{/if}

<style>
  .appearance-head { align-items: center; display: flex; gap: 16px; justify-content: space-between; margin-bottom: 20px; }
  .phone-reset { margin-top: 20px; }
  .appearance-head .settings-h { margin: 0; outline: none; }

  /* The preview is a picture of the window, so it runs to the card's edge instead of sitting in a frame of its own. */
  .stage { margin-bottom: 28px; overflow: hidden; }
  .stage-foot { align-items: center; border-top: 1px solid var(--line); display: flex; gap: 16px; justify-content: space-between; padding: 10px 12px 10px 16px; }
  .stage-name { display: flex; flex-direction: column; min-width: 0; }
  .stage-name strong { color: var(--ink); font-size: var(--fs-body); font-weight: 600; line-height: 1.4; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .stage-name span { color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.4; }

  .mode-grid { display: grid; gap: 14px; grid-template-columns: repeat(var(--modes), minmax(0, 1fr)); }
  .theme-grid { display: grid; gap: 14px; grid-template-columns: repeat(3, minmax(0, 1fr)); }
  .shelf-label { color: var(--ink-mute); font-size: var(--fs-small); font-weight: 500; margin: 20px 2px 8px; }
  .shelf-label:first-of-type { margin-top: 4px; }

  .look { min-width: 0; position: relative; }
  .look-picture { border-radius: 10px; outline: 1px solid var(--line-strong); outline-offset: -1px; overflow: hidden; position: relative; }
  /* Drawn over the picture: an outline there would sit under it. */
  .look-picture::after { border-radius: inherit; content: ''; inset: 0; outline: 1px solid color-mix(in srgb, var(--ink) 14%, transparent); outline-offset: -1px; position: absolute; }
  .look:hover .look-picture::after { outline-color: color-mix(in srgb, var(--ink) 34%, transparent); }
  .look.selected .look-picture::after { outline: 2px solid var(--focus); outline-offset: -2px; }
  .look-check {
    align-items: center;
    background: var(--accent);
    border-radius: 50%;
    bottom: 8px;
    color: var(--on-accent);
    display: flex;
    height: 20px;
    justify-content: center;
    left: 8px;
    opacity: 0;
    position: absolute;
    transform: scale(0.6);
    transition: opacity var(--ui-duration-fast) var(--ui-ease-out), transform var(--ui-duration-base) var(--ui-ease-spring);
    width: 20px;
    z-index: 1;
  }
  .selected .look-check { opacity: 1; transform: none; }
  /* The label is the button and covers the picture, so the whole card is one target. */
  .look-pick {
    background: transparent;
    border: 0;
    border-radius: 10px;
    color: var(--ink-soft);
    cursor: pointer;
    display: block;
    font-size: var(--fs-small);
    font-weight: 500;
    line-height: 20px;
    overflow: hidden;
    padding: 7px 2px 3px;
    text-align: left;
    text-overflow: ellipsis;
    white-space: nowrap;
    width: 100%;
  }
  .look-pick::before { content: ''; inset: 0; position: absolute; z-index: 1; }
  .selected .look-pick, .look:hover .look-pick { color: var(--ink); }
  .look-pick:focus-visible { outline: none; }
  .look-pick:focus-visible::before { border-radius: 10px; outline: 2px solid var(--focus); outline-offset: 3px; }
  .look-pick[aria-disabled='true'] { cursor: default; }
  .look-edit {
    align-items: center;
    background: var(--bg-elev);
    border: 0;
    border-radius: var(--r-xs);
    color: var(--ink-soft);
    cursor: pointer;
    display: flex;
    height: 28px;
    justify-content: center;
    opacity: 0;
    outline: 1px solid var(--line-strong);
    outline-offset: -1px;
    padding: 0;
    position: absolute;
    right: 8px;
    top: 8px;
    transition: opacity var(--ui-duration-fast) var(--ui-ease-out);
    width: 28px;
    z-index: 2;
  }
  .look:hover .look-edit, .look:focus-within .look-edit { opacity: 1; }
  .look-edit:hover { color: var(--ink); }
  .look-edit:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
  @media (hover: none) { .look-edit { opacity: 1; } }

  .fonts { display: flex; flex-wrap: wrap; gap: 6px; }
  .font { background: transparent; border: 1px solid var(--line-strong); border-radius: var(--r-sm); color: var(--ink-soft); cursor: pointer; font-size: 13px; font-weight: 500; height: 32px; padding: 0 12px; }
  .font:hover { background: var(--control-hover); }
  .font.selected { border-color: var(--accent); box-shadow: inset 0 0 0 1px var(--accent); color: var(--ink); }
  .font:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .font-default { font-family: 'Inter Variable', 'Inter', ui-sans-serif, sans-serif; }
  .font-system { font-family: system-ui, -apple-system, 'Segoe UI', 'Noto Sans', Ubuntu, Cantarell, sans-serif; }
  .font-mono { font-family: var(--mono); letter-spacing: -0.02em; }

  .notice {
    align-items: center;
    background: var(--bg-elev);
    border: 1px solid var(--line-strong);
    border-radius: var(--r-md);
    bottom: 16px;
    box-shadow: var(--shadow-popover);
    color: var(--ink);
    display: flex;
    font-size: var(--fs-small);
    font-weight: 500;
    gap: 6px;
    margin: 20px auto 0;
    max-width: 100%;
    min-height: 40px;
    padding: 4px 6px 4px 14px;
    position: sticky;
    width: fit-content;
    z-index: 4;
  }
  .notice[role='alert'] { color: var(--danger); padding-right: 14px; }
  .notice > span { margin-right: 6px; min-width: 0; }

  @container settings-panel (max-width: 520px) {
    .mode-grid { gap: 10px; }
    .theme-grid { gap: 10px; grid-template-columns: repeat(2, minmax(0, 1fr)); }
  }
  @container settings-panel (max-width: 420px) {
    .stage-foot { align-items: stretch; flex-direction: column; gap: 10px; padding: 12px 16px 14px; }
    :global(.look-row.ui-row) { grid-template-columns: minmax(0, 1fr); padding-block: 14px; row-gap: 10px; }
    :global(.look-row .ui-row-control) { justify-content: flex-start; }
  }
  :global(.app[data-android='true']) .look-check { bottom: auto; left: auto; right: 6px; top: 6px; }
  :global(.app[data-android='true']) .font { height: 40px; }
  :global(.app[data-android='true']) .appearance-head { margin: 0; }
  @media (prefers-reduced-motion: reduce) {
    .look-check { transition: opacity var(--ui-duration-fast) linear; transform: none; }
  }
</style>
