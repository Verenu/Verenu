<script lang="ts">
  import { untrack } from 'svelte';
  import { invoke } from '../tauri';
  import { formatIpcError, type ContextSubApp, type TitleMatchMode } from '../stores';
  import { assignSubApp, contextsStore, orderedContexts } from '../contextsStore.svelte';
  import CompactSelect from './CompactSelect.svelte';
  import AppIcon from './AppIcon.svelte';
  import Dialog from './Dialog.svelte';
  import Icon from './Icon.svelte';
  import {
    MATCH_MODES,
    SUB_APP_LABEL_LIMIT,
    SUB_APP_PATTERN_LIMIT,
    suggestLabel,
    titleRuleMatches,
    type SubAppCapture,
  } from '../subApps';

  let {
    sheet,
    onClose,
  }: {
    sheet: { mode: 'capture'; capture: SubAppCapture };
    onClose: () => void;
  } = $props();

  const capture = untrack(() => sheet.capture);
  const executable = capture.executable;
  const appName = capture.app_name || executable;

  let pattern = $state(capture.proposed_pattern);
  let label = $state(suggestLabel(capture.proposed_pattern));
  let matchMode = $state<TitleMatchMode>('contains');
  let saving = $state(false);
  let error = $state('');
  let labelInput = $state<HTMLInputElement | null>(null);
  /** Set once the sub-app exists, so a second try only repeats the part that failed. Its name and rule are fixed by then. */
  let created = $state.raw<ContextSubApp | null>(null);
  const locked = $derived(saving || created !== null);

  const matchesCapture = $derived(titleRuleMatches(pattern, matchMode, capture.window_title));
  const canSave = $derived(!saving && (created !== null || (pattern.trim().length > 0 && label.trim().length > 0)));
  const modeOptions = MATCH_MODES.map((mode) => ({ value: mode.id, label: mode.label }));

  const LATER = 0;
  let groupId = $state(LATER);
  const groupOptions = $derived([{ value: LATER, label: 'Decide later' }, ...orderedContexts(contextsStore.contexts).filter((context) => !context.is_everywhere).map((context) => ({ value: context.id, label: context.name }))]);

  async function save() {
    if (!canSave) return;
    saving = true;
    error = '';
    try {
      if (!created) {
        created = await invoke<ContextSubApp>('create_sub_app', { executable, appName, label: label.trim(), icon: null, titlePattern: pattern.trim(), matchMode });
        const saved = created;
        contextsStore.subApps = [...contextsStore.subApps.filter((item) => item.id !== saved.id), saved];
      }
      if (groupId !== LATER) await assignSubApp(created, groupId);
      onClose();
    } catch (err) {
      error = formatIpcError(err);
    } finally {
      saving = false;
    }
  }

  function onEnter(event: KeyboardEvent) {
    if (event.key !== 'Enter') return;
    event.preventDefault();
    void save();
  }

  /** Escape closes an open menu first. */
  function close() {
    if (!document.querySelector('.sub-app-sheet [aria-expanded="true"]')) onClose();
  }
</script>

<Dialog title="New sub-app" width={460} busy={saving} class="sub-app-sheet" initialFocus={() => labelInput} onclose={close}>
  <div class="source"><AppIcon exe={executable} label={appName} size={18} /><span>One window of {appName}</span></div>

  <div class="part">
    <label class="part-title" for="sub-app-label">Name</label>
    <input id="sub-app-label" class="ui-input" type="text" maxlength={SUB_APP_LABEL_LIMIT} placeholder="e.g. Acme Slack" bind:value={label} disabled={locked} bind:this={labelInput} autocomplete="off" onkeydown={onEnter} />
  </div>

  <div class="part">
    <span class="part-title">Window title</span>
    <div class="rule">
      <div class="mode" class:fixed={locked} inert={locked}><CompactSelect value={matchMode} options={modeOptions} label="Title match" onchange={(mode) => { matchMode = mode; }} /></div>
      <input class="ui-input" type="text" maxlength={SUB_APP_PATTERN_LIMIT} aria-label="Window title text" aria-describedby="sub-app-match" bind:value={pattern} disabled={locked} autocomplete="off" spellcheck="false" onkeydown={onEnter} />
    </div>
    <p id="sub-app-match" class="match" class:is-match={matchesCapture} role="status">
      <Icon name={matchesCapture ? 'check' : 'warning'} size={14} />{matchesCapture ? 'Matches the window you captured' : 'Does not match the window you captured'}
    </p>
  </div>

  {#if groupOptions.length > 1}
    <div class="part group-part">
      <span class="part-title">Context group</span>
      <CompactSelect value={groupId} options={groupOptions} label="Context group" openAbove onchange={(id) => { groupId = id; }} />
    </div>
  {/if}

  {#if error}<p class="save-error" role="alert">{error}</p>{/if}

  {#snippet footer()}
    <button type="button" class="btn-ghost" disabled={saving} onclick={onClose}>Cancel</button>
    <button type="button" class="btn-primary" onclick={() => void save()} disabled={!canSave}>{created ? 'Try again' : 'Create sub-app'}</button>
  {/snippet}
</Dialog>

<style>
  :global(.sub-app-sheet .dialog-body) { overflow: visible; }
  .source { display: flex; align-items: center; gap: var(--s-2); margin-top: -8px; color: var(--ink-mute); font-size: var(--fs-small); overflow-wrap: anywhere; }
  .part { margin-top: var(--s-4); }
  .part-title { display: block; margin-bottom: 6px; color: var(--ink-strong); font-size: var(--fs-small); font-weight: 500; }
  .part > .ui-input { width: 100%; }
  .rule { --ui-dropdown-trigger-height: 36px; display: flex; align-items: center; gap: var(--s-2); }
  .fixed { opacity: var(--ui-disabled-opacity); }
  .rule .ui-input { flex: 1 1 0; min-width: 0; }
  .match { display: flex; align-items: center; gap: 6px; margin: 6px 0 0; color: var(--danger); font-size: var(--fs-small); }
  .match.is-match { color: var(--success); }
  .group-part { display: flex; align-items: center; justify-content: space-between; gap: var(--s-4); }
  .group-part .part-title { margin: 0; }
  .save-error { margin: var(--s-4) 0 0; color: var(--danger); font-size: var(--fs-small); line-height: 1.5; }
</style>
