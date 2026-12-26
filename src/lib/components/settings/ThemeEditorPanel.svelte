<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { slide } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import { normalizeAccentColor } from '../../accentTheme';
  import {
    CUSTOM_THEME_FIELDS,
    THEME_NAME_MAX,
    basicThemePalette,
    deriveForeground,
    hasPaletteOverrides,
    isDarkColor,
    type CustomThemeField,
  } from '../../customTheme';
  import { MOTION_MS, motionMs } from '../../motion';
  import {
    confirmDiscardThemeEditor,
    deleteThemeFromEditor,
    isThemeEditorDirty,
    keepEditingTheme,
    requestCloseThemeEditor,
    saveThemeEditor,
    startThemeOver,
    themeEditor,
    themeNameError,
    updateThemeDraft,
  } from '../../themeEditor.svelte';
  import { readabilityIssues, resolvedColors, type ReadabilityIssue } from '../../themeReadability';
  import Icon from '../Icon.svelte';
  import Segmented from '../Segmented.svelte';

  type FieldId = CustomThemeField | 'accent';
  const fields: { id: FieldId; label: string; optional: boolean }[] = [
    CUSTOM_THEME_FIELDS[0],
    CUSTOM_THEME_FIELDS[1],
    { id: 'accent', label: 'Accent', optional: true },
    CUSTOM_THEME_FIELDS[2],
    CUSTOM_THEME_FIELDS[3],
  ];

  const editing = $derived(themeEditor.editingId !== null);
  const dark = $derived(isDarkColor(themeEditor.draft.palette.background));
  const resolved = $derived(resolvedColors(themeEditor.draft.palette));
  const issue = $derived(readabilityIssues(themeEditor.draft)[0] ?? null);
  const dirty = $derived(isThemeEditorDirty());

  function currentValue(field: FieldId): string | null {
    return field === 'accent' ? themeEditor.draft.accent : (themeEditor.draft.palette[field] ?? null);
  }

  /** The color on screen for a field, which for Auto is the one Verenu works out. */
  function shownColor(field: FieldId): string {
    const own = normalizeAccentColor(currentValue(field));
    if (own) return own;
    return (field === 'accent' || field === 'foreground' ? resolved.ink : resolved[field]).toUpperCase();
  }

  // What someone is typing, which may not be a color yet. A field that is not listed shows its current color.
  let typing = $state<Partial<Record<FieldId, string>>>({});
  let invalid = $state<Partial<Record<FieldId, boolean>>>({});
  const anyInvalid = $derived(Object.values(invalid).some(Boolean));

  let form: HTMLFormElement | null = $state(null);
  let nameInput: HTMLInputElement | null = $state(null);
  let nameTouched = $state(false);
  const nameError = $derived(nameTouched || themeEditor.error ? themeNameError() : null);

  onMount(() => {
    const opener = document.activeElement as HTMLElement | null;
    nameInput?.focus();
    nameInput?.select();
    return () => {
      cancelAnimationFrame(pickFrame);
      if (opener?.isConnected) opener.focus();
    };
  });

  function commit(field: FieldId, value: string | null) {
    if (field === 'accent') updateThemeDraft({ accent: value });
    // Until something else is chosen, text follows the background so a new theme is readable from the first pick.
    else if (field === 'background' && value && !hasPaletteOverrides(themeEditor.draft.palette)) {
      updateThemeDraft({ palette: { background: value, foreground: deriveForeground(value), sidebar: null, surface: null } });
    } else updateThemeDraft({ palette: { ...themeEditor.draft.palette, [field]: value } });
  }

  function clearTyping() {
    typing = {};
    invalid = {};
  }

  // A color picker reports every pixel of a drag. The window needs one update per frame.
  let pickFrame = 0;
  function pick(field: FieldId, value: string) {
    cancelAnimationFrame(pickFrame);
    pickFrame = requestAnimationFrame(() => {
      delete typing[field];
      delete invalid[field];
      commit(field, value.toUpperCase());
    });
  }

  function handleInput(field: FieldId, event: Event) {
    const text = (event.currentTarget as HTMLInputElement).value.replace(/^#+/, '').slice(0, 6).toUpperCase();
    typing[field] = text;
    delete invalid[field];
    if (/^[0-9A-F]{6}$/.test(text)) commit(field, `#${text}`);
  }

  function handleBlur(field: FieldId, optional: boolean) {
    const text = typing[field];
    if (text === undefined) return;
    if (text && !normalizeAccentColor(`#${text}`)) {
      invalid[field] = true;
      return;
    }
    if (!text && optional && currentValue(field)) commit(field, null);
    delete typing[field];
  }

  /** Several buttons here go away when used. Focus stays in the editor so Escape and Tab keep working. */
  async function keepFocus() {
    await tick();
    if (form && !form.contains(document.activeElement)) form.focus({ preventScroll: true });
  }

  function useAuto(field: FieldId) {
    delete typing[field];
    delete invalid[field];
    commit(field, null);
    void keepFocus();
  }

  function startOver() {
    startThemeOver();
    clearTyping();
    void keepFocus();
  }

  function keepEditing() {
    keepEditingTheme();
    void keepFocus();
  }

  function chooseBase(next: 'light' | 'dark') {
    if ((next === 'dark') === dark) return;
    updateThemeDraft({ palette: basicThemePalette(next === 'dark') });
    clearTyping();
  }

  function applyFix(fix: ReadabilityIssue['fix']) {
    updateThemeDraft(fix);
    clearTyping();
    void keepFocus();
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape') return;
    event.preventDefault();
    event.stopPropagation();
    void requestCloseThemeEditor();
  }

  function handleSubmit(event: SubmitEvent) {
    event.preventDefault();
    (document.activeElement as HTMLElement | null)?.blur();
    nameTouched = true;
    if (!anyInvalid) void saveThemeEditor();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<form
  bind:this={form}
  class="editor"
  tabindex="-1"
  role="group"
  aria-label={editing ? 'Edit theme' : 'Create theme'}
  onsubmit={handleSubmit}
  onkeydown={handleKeydown}
>
  <div class="head">
    <h3>{editing ? 'Edit theme' : 'Create theme'}</h3>
    {#if dirty}<button type="button" class="btn-quiet btn-compact" disabled={themeEditor.saving} onclick={startOver}>Start over</button>{/if}
    <button type="button" class="icon-btn" aria-label="Close theme editor" onclick={() => void requestCloseThemeEditor()}><Icon name="close" size={14} /></button>
  </div>

  <div class="line">
    <input
      bind:this={nameInput}
      class="name"
      class:invalid={!!nameError}
      value={themeEditor.draft.name}
      maxlength={THEME_NAME_MAX}
      placeholder="Name"
      aria-label="Name"
      autocomplete="off"
      spellcheck="false"
      aria-invalid={!!nameError}
      aria-describedby={nameError ? 'theme-name-error' : undefined}
      oninput={(event) => updateThemeDraft({ name: event.currentTarget.value })}
      onblur={() => (nameTouched = true)}
    />
    <Segmented
      value={dark ? 'dark' : 'light'}
      label="Theme base"
      options={[{ value: 'light', label: 'Light' }, { value: 'dark', label: 'Dark' }]}
      disabled={themeEditor.saving}
      onchange={chooseBase}
    />
  </div>
  {#if nameError}<p id="theme-name-error" class="error">{nameError}</p>{/if}

  <div class="fields">
    {#each fields as field (field.id)}
      {@const own = currentValue(field.id)}
      <div class="field" class:invalid={invalid[field.id]}>
        <label class="well" style:background={shownColor(field.id)}>
          <input
            type="color"
            value={shownColor(field.id).toLowerCase()}
            aria-label={`${field.label} color picker`}
            oninput={(event) => pick(field.id, event.currentTarget.value)}
          />
        </label>
        <label class="field-label" for={`theme-editor-${field.id}`}>{field.label}</label>
        {#if field.optional && own}
          <button type="button" class="auto" aria-label={`Set ${field.label.toLowerCase()} to automatic`} title="Back to automatic" onclick={() => useAuto(field.id)}>
            <Icon name="undo" size={13} />
          </button>
        {/if}
        <span class="hex">
          {#if typing[field.id] ?? own}<span aria-hidden="true">#</span>{/if}
          <input
            id={`theme-editor-${field.id}`}
            value={typing[field.id] ?? own?.replace(/^#/, '') ?? ''}
            placeholder={field.optional ? 'Auto' : ''}
            aria-label={`${field.label} hex value`}
            aria-invalid={!!invalid[field.id]}
            maxlength="7"
            spellcheck="false"
            autocomplete="off"
            oninput={(event) => handleInput(field.id, event)}
            onblur={() => handleBlur(field.id, field.optional)}
          />
        </span>
      </div>
    {/each}
  </div>

  {#if anyInvalid}
    <p class="error" role="alert">Use six digits for a color, like 1E1E2E.</p>
  {:else}
    <div class="readable" class:warn={issue} role="status">
      <Icon name={issue ? 'warning' : 'check'} size={14} stroke={2} />
      <span>{issue?.message ?? 'Everything is easy to read.'}</span>
      {#if issue}<button type="button" class="btn-ghost btn-compact" onclick={() => applyFix(issue.fix)}>Fix</button>{/if}
    </div>
  {/if}
  {#if themeEditor.error && themeEditor.error !== nameError}<p class="error" role="alert">{themeEditor.error}</p>{/if}

  {#if themeEditor.pendingAction}
    <div class="ask" role="alertdialog" aria-label="Discard unsaved changes" transition:slide={{ duration: motionMs(MOTION_MS.fast), easing: cubicOut }}>
      <p>Discard your changes?</p>
      <div class="actions">
        <button type="button" class="btn-ghost btn-compact" onclick={keepEditing}>Keep editing</button>
        <button type="button" class="btn-danger btn-compact" onclick={() => void confirmDiscardThemeEditor()}>Discard</button>
      </div>
    </div>
  {:else if themeEditor.confirmingDelete}
    <div class="ask" role="alertdialog" aria-label="Delete theme" transition:slide={{ duration: motionMs(MOTION_MS.fast), easing: cubicOut }}>
      <p>Delete "{themeEditor.draft.name}"? This cannot be undone.</p>
      <div class="actions">
        <button type="button" class="btn-ghost btn-compact" disabled={themeEditor.saving} onclick={() => (themeEditor.confirmingDelete = false)}>Keep theme</button>
        <button type="button" class="btn-danger btn-compact" disabled={themeEditor.saving} onclick={() => void deleteThemeFromEditor()}>Delete</button>
      </div>
    </div>
  {:else}
    <div class="actions">
      {#if editing}
        <button type="button" class="btn-quiet btn-compact delete" disabled={themeEditor.saving} onclick={() => (themeEditor.confirmingDelete = true)}>Delete</button>
      {/if}
      <button type="button" class="btn-ghost btn-compact" disabled={themeEditor.saving} onclick={() => void requestCloseThemeEditor()}>Cancel</button>
      <button type="submit" class="btn-primary btn-compact" disabled={themeEditor.saving || anyInvalid}>Save theme</button>
    </div>
  {/if}
</form>

<style>
  .editor { outline: none; display: flex; flex-direction: column; gap: 12px; padding: 12px 14px 14px; }
  .head { align-items: center; display: flex; gap: 4px; min-height: 28px; }
  h3 { color: var(--ink); flex: 1; font-size: var(--fs-body); font-weight: 600; margin: 0; }
  .line { align-items: center; display: flex; gap: 8px; }
  .name { background: var(--paper); border: 1px solid var(--line-strong); border-radius: var(--r-sm); color: var(--ink); flex: 1; font: 500 13px var(--sans); height: 32px; min-width: 0; outline: 0; padding: 0 10px; }
  .name:focus { border-color: var(--accent); box-shadow: var(--ui-focus-ring); }
  .name.invalid { border-color: var(--danger); }

  .fields { display: flex; flex-direction: column; }
  .field { align-items: center; border-radius: var(--r-xs); display: flex; gap: 10px; height: 38px; position: relative; }
  .field + .field { border-top: 1px solid var(--line-soft); }
  .well { border-radius: var(--r-xs); box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--ink) 18%, transparent); cursor: pointer; flex: none; height: 24px; overflow: hidden; position: relative; width: 36px; }
  .well:focus-within { outline: 2px solid var(--accent); outline-offset: 2px; }
  .well input { cursor: pointer; height: 100%; inset: 0; opacity: 0; position: absolute; width: 100%; }
  .field-label { color: var(--ink); flex: 1; font-size: 13px; }
  .hex { align-items: center; color: var(--ink-mute); display: flex; font: var(--fs-small) var(--mono); justify-content: flex-end; width: 74px; }
  .hex input { background: transparent; border: 0; border-radius: 3px; color: var(--ink-soft); font: inherit; min-width: 0; outline: 0; padding: 4px 0 4px 1px; text-align: right; width: 6.4ch; }
  .hex input:focus { color: var(--ink); }
  .hex:focus-within { box-shadow: 0 1.5px 0 var(--accent); }
  .hex input::placeholder { color: var(--ink-mute); font-family: var(--sans); opacity: 1; }
  .invalid .hex input { color: var(--danger); }
  .auto { align-items: center; background: transparent; border: 0; border-radius: var(--r-xs); color: var(--ink-mute); cursor: pointer; display: flex; height: 24px; justify-content: center; padding: 0; width: 24px; }
  .auto:hover { background: var(--control-hover); color: var(--ink); }
  .auto:focus-visible { outline: 2px solid var(--accent); }

  /* Always there, so a warning does not push the buttons around. */
  .readable { align-items: center; border-radius: var(--r-sm); color: var(--ink-mute); display: flex; font-size: var(--fs-small); gap: 8px; line-height: 1.4; min-height: 32px; }
  .readable > span { flex: 1; }
  .readable :global(svg) { color: var(--success); }
  .readable.warn { background: var(--warning-bg); color: var(--ink); padding: 6px 8px 6px 10px; }
  .readable.warn > :global(svg) { color: var(--warning); }

  .error { color: var(--danger); font-size: var(--fs-small); line-height: 1.4; margin: 0; }
  .actions { align-items: center; display: flex; gap: 8px; justify-content: flex-end; }
  .delete { margin-right: auto; }
  .ask { display: flex; flex-direction: column; gap: 10px; }
  .ask p { color: var(--ink); font-size: 13px; line-height: 1.45; margin: 0; }
</style>
