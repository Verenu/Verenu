<script lang="ts">
  import { untrack } from 'svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import { isAndroid, isLinux, isMac } from '../../platform';
  import { appStore } from '../../stores';
  import { unfold } from '../../motion';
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
  import { accentPickedInTheme, isPlainInk } from '../../accentTheme';
  import { applyLook, appearanceSettled, snapshotAppearance, type AppearanceSnapshot } from '../../appearanceActions';
  import { effectiveAccent, resolvePalette } from '../../omarchyTheme';
  import { guardThemeEditor, openThemeEditor, themeEditor } from '../../themeEditor.svelte';
  import { DEFAULT_INTERFACE_FONT, INTERFACE_FONT_OPTIONS, applyInterfaceFont, normalizeInterfaceFont } from '../../interfaceFont';
  import { nightlyArtBlock, nightlyArtOffered } from '../../nightlyArt/availability';
  import { radioKeydown } from '../../radioKeys';
  import type { ScopedLook } from '../../themeScope';
  import { invoke } from '../../tauri';
  import Group from '../Group.svelte';
  import Icon from '../Icon.svelte';
  import Notice from '../Notice.svelte';
  import Row from '../Row.svelte';
  import Toggle from '../Toggle.svelte';
  import AccentSwatches from './AccentSwatches.svelte';
  import PillEdgePicker from './PillEdgePicker.svelte';
  import ThemePreview from './ThemePreview.svelte';

  type Theme = { key: string; name: string; palette: CustomTheme; accent: string | null; saved: SavedTheme | null };
  type Change = { label: string; look: AppearanceSnapshot; font: InterfaceFont };

  const modes: { id: AppearanceMode; label: string }[] = $derived([
    { id: 'system', label: 'System' },
    { id: 'light', label: 'Light' },
    { id: 'dark', label: 'Dark' },
    ...(isLinux && !isAndroid && appStore.appearanceMode === 'omarchy'
      ? [{ id: 'omarchy' as const, label: 'Omarchy' }]
      : []),
  ]);

  const ACCENT_CHANGE = 'Changed the accent color';
  const SAVE_FAILED = 'Could not save that. Your previous look is back.';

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
  const isDefaultLook = $derived(
    appStore.appearanceMode === 'system' && appStore.accentColor === null && appStore.interfaceFont === DEFAULT_INTERFACE_FONT,
  );
  const currentPalette = $derived(resolvePalette(appStore.appearanceMode, appStore.omarchyTheme, appStore.customTheme));
  const systemDark = new MediaQuery('(prefers-color-scheme: dark)');
  const themeDefaultAccent = $derived.by(() => {
    if (currentPalette) return effectiveAccent(null, currentPalette) ?? (currentPalette.mode === 'dark' ? '#FFFFFF' : '#000000');
    const dark = appStore.appearanceMode === 'dark'
      || (appStore.appearanceMode === 'system' && systemDark.current);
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

  /** "No theme" takes the first place in the row, so there is always one click back to the normal look. */
  const FIRST_ROW = 4;
  let allThemes = $state(false);
  const everyTheme = $derived([...themes, ...builtIn]);
  function firstKeys(): string[] {
    const row = everyTheme.slice(0, FIRST_ROW);
    const current = everyTheme.find(themeSelected);
    return (current && !row.includes(current) ? [...row.slice(0, -1), current] : row).map((theme) => theme.key);
  }
  /** Chosen while the list is closed, with the theme in use always in it. An open list keeps its order while someone tries themes. */
  let rowKeys = $state.raw<string[]>([]);
  $effect.pre(() => {
    const next = firstKeys();
    if (!allThemes || untrack(() => rowKeys).some((key) => !everyTheme.some((theme) => theme.key === key))) rowKeys = next;
  });
  const firstRow = $derived(everyTheme.filter((theme) => rowKeys.includes(theme.key)));
  const moreShelves = $derived(shelves
    .map((shelf) => ({ ...shelf, themes: shelf.themes.filter((theme) => !rowKeys.includes(theme.key)) }))
    .filter((shelf) => shelf.themes.length));

  /** What the window goes back to when a theme is turned off: the mode in use before it. */
  const PLAIN_MODE_KEY = 'verenu:mode-before-theme';
  function plainMode(): AppearanceMode {
    try {
      const stored = localStorage.getItem(PLAIN_MODE_KEY);
      if (stored === 'light' || stored === 'dark' || (stored === 'omarchy' && appStore.omarchyTheme)) return stored;
    } catch { /* Private storage can be off. System is a fine place to land. */ }
    return 'system';
  }
  function rememberPlainMode() {
    if (customMode) return;
    try { localStorage.setItem(PLAIN_MODE_KEY, appStore.appearanceMode); } catch { /* See plainMode. */ }
  }
  const themeName = $derived(activeSaved?.name ?? activePreset?.label ?? 'your colors');

  function stockLook(theme: 'light' | 'dark'): ScopedLook {
    return { theme, palette: null, accent: isPlainInk(carriedAccent) ? null : carriedAccent };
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

  /** Long enough to read and reach Undo. Ctrl+Z keeps working after the notice has left. */
  const NOTICE_MS = 8000;
  let noticeOpen = $state(false);
  let noticeTimer: ReturnType<typeof setTimeout> | undefined;
  function showNotice() {
    noticeOpen = true;
    clearTimeout(noticeTimer);
    noticeTimer = setTimeout(() => { noticeOpen = false; }, NOTICE_MS);
  }
  $effect(() => () => clearTimeout(noticeTimer));

  function record(label: string): Change {
    const change = { label, look: snapshotAppearance(), font: appStore.interfaceFont };
    changes = [...changes.slice(-19), change];
    showNotice();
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
    rememberPlainMode();
    void guardThemeEditor(() => void changeLook(`Switched to ${theme.name}`, () => ({
      mode: 'custom', customTheme: theme.palette, accent: theme.accent, themeId: theme.saved?.id ?? null,
    })));
  }

  function turnThemeOff() {
    if (busy || (!customMode && !themeEditor.open)) return;
    void guardThemeEditor(() => void changeLook('Theme turned off', (from) => ({ ...from, mode: plainMode(), accent: carriedAccent })));
  }

  function chooseAccent(picked: string | null) {
    const color = currentPalette ? accentPickedInTheme(picked) : picked;
    if (busy || color === appStore.accentColor) return;
    // Dragging through the color picker is one change, not fifty.
    const sameDrag = lastChange?.label === ACCENT_CHANGE && Date.now() - accentChangedAt < 1200;
    accentChangedAt = Date.now();
    if (sameDrag) {
      showNotice();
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

  /** The saved choice stays while a look rules the picture out, so it comes back with a look that has it. */
  const artBlock = $derived(nightlyArtBlock());
  const ART_BLOCKED = {
    theme: 'Not available with a theme. Turn off the theme to use it.',
    omarchy: 'Not available with Omarchy colors. Choose Light or Dark to use it.',
    accent: 'Not available with a custom accent. Choose Default or one of the colors above.',
  };
  let artError = $state(false);

  async function toggleNightlyArt(on: boolean) {
    const previous = appStore.nightlyArtEnabled;
    const version = ++appStore.nightlyArtChangeVersion;
    appStore.nightlyArtEnabled = on;
    try {
      await saveSetting('nightly_art_enabled', on);
    } catch (err) {
      console.error('save nightly_art_enabled failed:', err);
      artError = true;
      if (version === appStore.nightlyArtChangeVersion) appStore.nightlyArtEnabled = previous;
    }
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
    noticeOpen = false;
    error = '';
    document.querySelector<HTMLElement>('.appearance-head .settings-h')?.focus({ preventScroll: true });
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

</script>

<svelte:window onkeydown={handleKeydown} />

{#snippet swatch(theme: Theme)}
  {@const selected = themeSelected(theme)}
  <div class="look" class:selected>
    <div class="look-picture">
      <ThemePreview look={themeLook(theme)} />
      <span class="look-check" aria-hidden="true"><Icon name="check" size={11} stroke={3} /></span>
    </div>
    <button type="button" class="look-pick" aria-pressed={selected} aria-disabled={busy} title={theme.name} onclick={() => chooseTheme(theme)}>{theme.name}</button>
    <button
      type="button"
      class="look-edit"
      aria-disabled={busy}
      aria-label={theme.key === 'unsaved' ? 'Save custom colors as a theme' : `${theme.saved ? 'Edit' : 'Customize'} ${theme.name}`}
      title={theme.key === 'unsaved' ? 'Save as a theme' : theme.saved ? 'Edit' : 'Customize a copy'}
      onclick={() => customize(theme)}
    ><Icon name="pencil" size={13} /></button>
  </div>
{/snippet}

{#snippet noTheme()}
  <div class="look" class:selected={!customMode}>
    <div class="look-picture">
      <ThemePreview look={modeLook('system')} other={appStore.omarchyTheme ? null : stockLook('dark')} />
      <span class="look-check" aria-hidden="true"><Icon name="check" size={11} stroke={3} /></span>
    </div>
    <button type="button" class="look-pick" aria-pressed={!customMode} aria-disabled={busy} onclick={turnThemeOff}>No theme</button>
  </div>
{/snippet}

{#snippet resetButton()}
  {#if customMode && !isAndroid}
    <button type="button" class="btn-ghost btn-compact" title="Turn off {themeName}" aria-disabled={busy} onclick={turnThemeOff}>Turn off theme</button>
  {/if}
  <button type="button" class="btn-ghost btn-compact" disabled={isDefaultLook} aria-disabled={busy || fontSaving} onclick={reset}>Reset look</button>
{/snippet}

<div class="appearance-head">
  <h2 class="settings-h" tabindex="-1">Appearance</h2>
  {#if !isAndroid}<div class="head-actions">{@render resetButton()}</div>{/if}
</div>

<Group title="Mode" flush target="appearance-mode">
  <div class="mode-grid" style:--modes={modes.length} role="radiogroup" aria-label="Mode">
    {#each modes as mode, index (mode.id)}
      {@const checked = appStore.appearanceMode === mode.id}
      <div class="look" class:selected={checked}>
        <div class="look-picture">
          <ThemePreview look={modeLook(mode.id)} other={mode.id === 'system' && !appStore.omarchyTheme ? stockLook('dark') : null} />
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

{#if !isAndroid}
  <Group title="Pill position">
    <div class="pill-edge"><PillEdgePicker /></div>
  </Group>
{/if}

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
{#if nightlyArtOffered()}
  <Group title="Nightly version">
    <Row
      label="Nightly art"
      target="appearance-nightly-art"
      description={artBlock ? ART_BLOCKED[artBlock] : 'A lake at night behind the logo in the sidebar.'}
    >
      <Toggle label="Nightly art" checked={!artBlock && appStore.nightlyArtEnabled === true} disabled={artBlock !== null} onchange={toggleNightlyArt} bind:error={artError} />
    </Row>
  </Group>
{/if}
{#if isAndroid}<div class="phone-reset">{@render resetButton()}</div>{/if}

{#if !isAndroid}
  <Group title="Themes" flush target="appearance-themes">
    {#snippet actions()}
      <button type="button" class="btn-ghost btn-compact" aria-disabled={busy} onclick={createTheme}><Icon name="plus" size={14} />Create theme</button>
    {/snippet}
    <div class="theme-grid" role="group" aria-label="Themes">
      {@render noTheme()}
      {#each firstRow as theme (theme.key)}{@render swatch(theme)}{/each}
    </div>
    {#if allThemes}
      <div id="all-themes" transition:unfold>
        {#each moreShelves as shelf (shelf.label)}
          <h3 class="shelf-label">{shelf.label}</h3>
          <div class="theme-grid" role="group" aria-label="{shelf.label} themes">
            {#each shelf.themes as theme (theme.key)}{@render swatch(theme)}{/each}
          </div>
        {/each}
      </div>
    {/if}
    {#if everyTheme.length > firstRow.length}
      <button type="button" class="btn-quiet btn-compact all-themes" aria-expanded={allThemes} aria-controls={allThemes ? 'all-themes' : undefined} onclick={() => (allThemes = !allThemes)}>{allThemes ? 'Show fewer' : `Show all ${everyTheme.length} themes`}<Icon name="chevronDown" size={14} /></button>
    {/if}
  </Group>
{/if}

{#if error}
  <Notice text={error} error />
{:else if noticeOpen && lastChange && !themeEditor.open}
  <Notice text={lastChange.label} busy={busy || fontSaving} keys="Control+Z Meta+Z" onundo={undo} onclose={() => { noticeOpen = false; }} />
{/if}

<style>
  .appearance-head { align-items: center; display: flex; gap: 16px; justify-content: space-between; margin-bottom: 20px; }
  .head-actions { display: flex; gap: 8px; }
  .phone-reset { margin-top: 20px; }
  .appearance-head .settings-h { margin: 0; outline: none; }

  .mode-grid { display: grid; gap: 14px; grid-template-columns: repeat(var(--modes), minmax(0, 1fr)); }
  .theme-grid { display: grid; gap: 12px; grid-template-columns: repeat(5, minmax(0, 1fr)); }
  .all-themes { margin: var(--s-2) 0 0 calc(var(--s-3) * -1); }

  .all-themes > :global(svg) { transition: transform var(--ui-duration-base) var(--ui-ease-out); }
  .all-themes[aria-expanded='true'] > :global(svg) { transform: rotate(180deg); }
  .shelf-label { color: var(--ink-mute); font-size: var(--fs-small); font-weight: 500; margin: 20px 2px 8px; }

  .look { min-width: 0; position: relative; }
  .look-picture { border-radius: 10px; outline: 1px solid var(--line-strong); outline-offset: -1px; overflow: hidden; position: relative; }
  /* Drawn over the picture: an outline there would sit under it. */
  .look-picture::after { border-radius: inherit; content: ''; inset: 0; outline: 1px solid color-mix(in srgb, var(--ink) 14%, transparent); outline-offset: -1px; position: absolute; }
  .look:hover .look-picture::after { outline-color: color-mix(in srgb, var(--ink) 34%, transparent); }
  .look.selected .look-picture::after { z-index: 1; outline: 2px solid var(--focus); outline-offset: -2px; }
  .look-check {
    align-items: center;
    background: var(--accent);
    border-radius: 50%;
    bottom: 7px;
    color: var(--on-accent);
    display: flex;
    height: 18px;
    justify-content: center;
    left: 7px;
    opacity: 0;
    position: absolute;
    transform: scale(0.6);
    transition: opacity var(--ui-duration-fast) var(--ui-ease-out), transform var(--ui-duration-base) var(--ui-ease-spring);
    width: 18px;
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
    height: 24px;
    justify-content: center;
    opacity: 0;
    outline: 1px solid var(--line-strong);
    outline-offset: -1px;
    padding: 0;
    position: absolute;
    right: 5px;
    top: 5px;
    transition: opacity var(--ui-duration-fast) var(--ui-ease-out);
    width: 24px;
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

  @container settings-panel (max-width: 520px) {
    .mode-grid { gap: 10px; }
    .theme-grid { gap: 10px; grid-template-columns: repeat(3, minmax(0, 1fr)); }
  }
  @container settings-panel (max-width: 420px) {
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
