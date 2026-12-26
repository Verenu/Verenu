<script lang="ts">
  import { onMount } from 'svelte';
  import { fade } from 'svelte/transition';
  import { invoke, emit, listen } from '../tauri';
  import {
    appLabel, contextsStore, loadContexts, loadInstalledApps, loadStyleDefaults, orderedContexts, selectContext, selectedContext,
  } from '../contextsStore.svelte';
  import type { AppMapping } from '../appMappings';
  import { joinNames } from '../contextTargets';
  import { classifyIpcError } from '../errors';
  import { MOTION_MS, MOTION_PX, motionMs, motionPx, pageSwap } from '../motion';
  import { isAndroid } from '../platform';
  import { loadDesktopShortcuts } from '../shortcutStatus.svelte';
  import { appStore, type Context } from '../stores';
  import Callout from '../components/Callout.svelte';
  import ContextIcon from '../components/ContextIcon.svelte';
  import Icon from '../components/Icon.svelte';
  import ContextLibrary from './contexts/ContextLibrary.svelte';
  import EditContextDialog from './contexts/EditContextDialog.svelte';
  import NewContextDialog from './contexts/NewContextDialog.svelte';
  import WhatItChanges from './contexts/WhatItChanges.svelte';
  import WhereItApplies from './contexts/WhereItApplies.svelte';
  import { fmtDate } from './sharedListHelpers';

  const MAX_USER_CONTEXTS = 200;

  type Stats = { dictations: number; words: number; last_used_at: string | null };

  const context = $derived(selectedContext());
  const atLimit = $derived(contextsStore.contexts.filter((item) => !item.is_everywhere).length >= MAX_USER_CONTEXTS);

  let error = $state('');
  let mappings = $state<AppMapping[]>([]);
  let dialog = $state<{ mode: 'create' } | { mode: 'edit'; context: Context } | null>(null);
  let stats = $state<{ id: number; value: Stats } | null>(null);
  let library = $state<ContextLibrary | null>(null);
  const shownStats = $derived(stats && stats.id === context?.id && stats.value.dictations > 0 ? stats.value : null);

  function showError(message: string) {
    library?.dismissMenu();
    error = message;
  }

  async function loadStats(id: number) {
    try {
      const value = await invoke<Stats | null>('get_context_stats', { contextId: id });
      const next = value ? { id, value } : null;
      // Only numbers that appear, change, or leave can move the row an open menu belongs to.
      const before = JSON.stringify(shownStats);
      stats = next;
      if (JSON.stringify(shownStats) !== before) library?.dismissMenu();
    } catch {
      stats = null;
    }
  }

  function where(item: Context): string {
    if (item.is_everywhere) return 'Used for every dictation. A group can change it for the apps and websites you pick.';
    const names = [
      ...contextsStore.targets.filter((target) => target.context_id === item.id).map((target) => appLabel(target.executable, target.app_name)),
      ...contextsStore.websites.filter((site) => site.context_id === item.id).map((site) => site.domain),
      ...(isAndroid ? [] : contextsStore.subApps.filter((subApp) => subApp.context_id === item.id).map((subApp) => subApp.label)),
    ];
    return names.length ? `Used when you dictate in ${joinNames(names)}.` : 'Not used anywhere yet.';
  }

  onMount(() => {
    let mounted = true;
    let stop: (() => void) | null = null;
    void listen('verenu:context-updated', () => { void loadContexts(true).then(() => library?.dismissMenu()); })
      .then((unlisten) => { if (mounted) stop = unlisten; else unlisten(); }).catch(() => {});
    void loadDesktopShortcuts();
    void loadContexts(true).then(() => { if (mounted && contextsStore.error) error = contextsStore.error; });
    void Promise.all([
      loadStyleDefaults(),
      loadInstalledApps(),
      invoke<AppMapping[] | null>('get_app_mappings').then((list) => { mappings = list ?? []; }),
    ]).catch((reason) => { if (mounted) error = classifyIpcError(reason).message; });
    return () => { mounted = false; stop?.(); };
  });

  $effect(() => {
    const request = contextsStore.modalRequest;
    if (!request) return;
    contextsStore.modalRequest = null;
    if (request.mode === 'create') {
      if (atLimit) error = 'You have 200 context groups, which is the most Verenu keeps. Delete one to make room.';
      else dialog = { mode: 'create' };
      return;
    }
    contextsStore.selectedId = request.id;
    const target = contextsStore.contexts.find((item) => item.id === request.id);
    if (target) dialog = { mode: 'edit', context: target };
  });
</script>

<div class="content-inner contexts-page">
  <div class="ctx-chips" role="tablist" aria-label="Context groups">
    {#each orderedContexts(contextsStore.contexts) as chip (chip.id)}
      <button type="button" role="tab" class="ctx-chip ui-focus-ring" class:active={context?.id === chip.id} aria-selected={context?.id === chip.id} onclick={() => selectContext(chip.id)}>{chip.name}</button>
    {/each}
    <button type="button" class="ctx-chip ctx-chip-add ui-focus-ring" aria-label="New context group" onclick={() => (contextsStore.modalRequest = { mode: 'create' })}><Icon name="plus" size={14} />New</button>
  </div>

  {#if error}
    <div class="load-warning"><Callout severity="error" onDismiss={() => { error = ''; }}>{error}</Callout></div>
  {/if}

  <main class="context-main">
    {#key context?.id}
      {#if context}
        <div class="context-content"
          in:pageSwap|global={{ axis: 'y', distance: contextsStore.selectDir * motionPx(MOTION_PX.page), duration: motionMs(MOTION_MS.panel) }}
          out:pageSwap|global={{ axis: 'y', distance: -contextsStore.selectDir * motionPx(MOTION_PX.lift), duration: motionMs(MOTION_MS.base) }}>
          <header class="context-header">
            <div class="context-heading">
              <div class="title-line">
                <h2 class="ui-page-title" dir="auto">{context.name}</h2>
                <button class="icon-btn" type="button" aria-label="Edit context group" title={context.is_everywhere ? 'Change name and icon' : 'Change name and icon, or delete'} onclick={() => { dialog = { mode: 'edit', context }; }}><Icon name="pencil" size={15} /></button>
              </div>
              <p class="ui-page-desc">{where(context)}</p>
            </div>
            {#if shownStats}
              <p class="context-stats" in:fade={{ duration: motionMs(MOTION_MS.base) }}>
                <strong>{shownStats.words.toLocaleString()}</strong> {shownStats.words === 1 ? 'word' : 'words'} in <strong>{shownStats.dictations.toLocaleString()}</strong> {shownStats.dictations === 1 ? 'dictation' : 'dictations'}{#if shownStats.last_used_at}<br><span class="last-used">Last used {fmtDate(shownStats.last_used_at).toLowerCase()}</span>{/if}
              </p>
            {/if}
          </header>

          {#if !appStore.cleanupEnabled}
            <div class="load-warning"><Callout severity="info" title="Cleanup is turned off" action={{ label: 'Turn cleanup on', onclick: () => emit('open-flow:open-settings-section', 'text') }}>Cleanup, tone, and instructions have no effect until it is on. Your choices are kept.</Callout></div>
          {/if}

          {#if !context.is_everywhere}<WhereItApplies {context} onerror={showError} />{/if}
          <WhatItChanges {context} {mappings} onerror={showError} />
          <ContextLibrary bind:this={library} {context} onerror={showError} onitems={() => void loadStats(context.id)} />
        </div>
      {/if}
    {/key}
  </main>
</div>

{#if dialog?.mode === 'create'}
  <NewContextDialog onclose={() => { dialog = null; }} onerror={showError} />
{:else if dialog?.mode === 'edit'}
  <EditContextDialog context={dialog.context} onclose={() => { dialog = null; }} />
{/if}

<style>
  .contexts-page { width: min(100%, var(--page-column)); min-width: 0; margin-inline: auto; padding: var(--page-pad-y) var(--page-pad-x) 48px; }
  .load-warning { margin-bottom: var(--s-6); }
  .context-main { display: grid; }
  .context-content { grid-area: 1 / 1; min-width: 0; container: context-page / inline-size; }

  .context-header { display: flex; flex-wrap: wrap; align-items: flex-end; justify-content: space-between; gap: var(--s-2) var(--s-6); margin: var(--native-chrome-below-clearance, 0px) 0 var(--s-6); }
  .context-heading { min-width: 0; }
  .title-line { display: flex; align-items: center; gap: 6px; min-width: 0; }
  .title-line h2 { min-width: 0; overflow-wrap: anywhere; }
  .title-line .icon-btn { flex: 0 0 auto; margin-block: -4px; }
  .context-stats { flex: 0 0 auto; margin: 0; color: var(--ink-mute); font-size: var(--fs-small); font-variant-numeric: tabular-nums; line-height: 1.5; text-align: right; }
  .context-stats strong { color: var(--ink-soft); font-weight: 600; }

  /* With no room beside the title, the numbers read as one line under it. */
  @container context-page (max-width: 560px) { .context-stats { text-align: left; } .context-stats br { display: none; } .last-used { margin-left: var(--s-3); } }

  .ctx-chips { display: none; }
  :global(.app[data-compact-nav='true']) .ctx-chips { display: flex; gap: var(--s-2); margin: 0 calc(-1 * var(--page-pad-x)) var(--s-4); padding: 2px var(--page-pad-x); overflow-x: auto; scrollbar-width: none; }
  .ctx-chip { display: inline-flex; flex: 0 0 auto; align-items: center; gap: 5px; max-width: 240px; min-height: 36px; padding: 0 14px; overflow: hidden; border: 1px solid var(--line-strong); border-radius: var(--r-full); background: transparent; color: var(--ink-soft); font-size: var(--fs-body); font-weight: 500; text-overflow: ellipsis; white-space: nowrap; }
  .ctx-chip.active { border-color: var(--ink); background: var(--ink); color: var(--paper); }
  .ctx-chip-add { border-style: dashed; color: var(--ink-mute); }
  :global(.app[data-android='true']) .ctx-chip { min-height: 44px; }

  /* Android styles written for the older header split it into loose items. */
  :global(.app[data-android='true']) .context-header > .context-heading { display: block; width: 100%; }
  :global(.app[data-android='true']) .context-header .title-line h2 { flex: 0 1 auto; }
  :global(.app[data-android='true']) .context-stats { text-align: left; }
</style>
