<script lang="ts">
  import { appStore } from '../../stores';
  import type { AppearanceMode } from '../../settings';
  import { findActiveSavedTheme, CUSTOM_THEME_PRESETS, sameThemeColors } from '../../customTheme';
  import { setAppearanceMode } from '../../appearanceActions';
  import { guardThemeEditor, themeEditor } from '../../themeEditor.svelte';
  import { directionFromOrder, SETTINGS_SECTION_ORDER } from '../../motion';
  import Segmented from '../Segmented.svelte';

  const modes: { value: AppearanceMode; label: string }[] = [
    { value: 'system', label: 'System' },
    { value: 'light', label: 'Light' },
    { value: 'dark', label: 'Dark' },
  ];

  let error = $state('');

  const themeName = $derived.by(() => {
    if (appStore.appearanceMode === 'omarchy') return 'Omarchy';
    if (appStore.appearanceMode !== 'custom') return null;
    return findActiveSavedTheme(appStore.savedThemes, appStore.customTheme, appStore.activeThemeId)?.name
      ?? CUSTOM_THEME_PRESETS.find((preset) => sameThemeColors(preset.theme, appStore.customTheme))?.label
      ?? 'custom colors';
  });

  function choose(mode: AppearanceMode) {
    void guardThemeEditor(async () => {
      error = (await setAppearanceMode(mode)) ? '' : 'Could not save that. Your previous look is back.';
    });
  }

  function openAppearance() {
    appStore.settingsAnimDir = directionFromOrder(appStore.settingsSection, 'appearance', SETTINGS_SECTION_ORDER);
    appStore.settingsSection = 'appearance';
  }
</script>

<div class="setting-row" data-setting-target="general-appearance">
  <div>
    <div class="label">Appearance</div>
    <div class="desc">
      {#if themeName}Using {themeName}.{:else}Themes, accent, and font are in{/if}
      <button type="button" class="ui-link" onclick={openAppearance}>{themeName ? 'Change theme' : 'Appearance'}</button>{#if !themeName}.{/if}
    </div>
    {#if error}<p class="quick-error" role="alert">{error}</p>{/if}
  </div>
  <Segmented value={appStore.appearanceMode} options={modes} label="Appearance" optionClass="appearance-option" disabled={themeEditor.saving} onchange={choose} />
</div>

<style>
  .quick-error { color: var(--danger); font-size: var(--fs-small); line-height: 1.45; margin: 4px 0 0; }
</style>
