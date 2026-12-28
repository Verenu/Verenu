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
  import { MOTION_MS, MOTION_PX, motionMs, motionPx, pageGone, pageSwap } from '../motion';
  import { isAndroid } from '../platform';
  import { loadDesktopShortcuts } from '../shortcutStatus.svelte';
  import { appStore, type Context, type PageId } from '../stores';
  import Callout from '../components/Callout.svelte';
  import ContextIcon from '../components/ContextIcon.svelte';
  import Icon from '../components/Icon.svelte';
  import ContextLibrary from './contexts/ContextLibrary.svelte';
  import EditContextDialog from './contexts/EditContextDialog.svelte';
  import NewContextDialog from './contexts/NewContextDialog.svelte';
  import WhatItChanges from './contexts/WhatItChanges.svelte';
  import WhereItApplies from './contexts/WhereItApplies.svelte';

  const MAX_USER_CONTEXTS = 200;

  const context = $derived(selectedContext());
  const atLimit = $derived(contextsStore.contexts.filter((item) => !item.is_everywhere).length >= MAX_USER_CONTEXTS);

  /** Why the page could not load. */
  let error = $state('');
  let mappings = $state<AppMapping[]>([]);
  let dialog = $state<{ mode: 'create'; from?: PageId; selected: number | null } | { mode: 'edit'; context: Context } | null>(null);
  let library = $state<ContextLibrary | null>(null);

  /** Canceling goes back to the page the button was pressed on. A new group is selected, so it stays open. */
  function closeCreate() {
    if (dialog?.mode === 'create' && dialog.from && contextsStore.selectedId === dialog.selected) appStore.currentPage = dialog.from;
    dialog = null;
  }

  /** A change that failed says so in a message over the page, so nothing on it moves. */
  function showError(message: string) {
    library?.dismissMenu();
    void emit('verenu:error', message);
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
      if (atLimit) showError('You have 200 context groups, which is the most Verenu keeps. Delete one to make room.');
      else dialog = { mode: 'create', from: request.from, selected: contextsStore.selectedId };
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
          out:pageGone|global>
          <header class="context-header">
            <div class="context-heading">
              <div class="title-line">
                <h2 class="ui-page-title" dir="auto">{context.name}</h2>
                <button class="icon-btn" type="button" aria-label="Edit context group" title={context.is_everywhere ? 'Change name and icon' : 'Change name and icon, or delete'} onclick={() => { dialog = { mode: 'edit', context }; }}><Icon name="pencil" size={15} /></button>
              </div>
              {#if context.is_everywhere}<p class="ui-page-desc">Used for every dictation, unless a group says otherwise.</p>{/if}
            </div>
          </header>

          {#if !appStore.cleanupEnabled}
            <div class="load-warning"><Callout severity="info" title="Cleanup is turned off" action={{ label: 'Turn cleanup on', onclick: () => emit('open-flow:open-settings-section', 'text') }}>Your choices here are kept.</Callout></div>
          {/if}

          {#if !context.is_everywhere}<WhereItApplies {context} onerror={showError} />{/if}
          <WhatItChanges {context} {mappings} onerror={showError} />
          <ContextLibrary bind:this={library} {context} onerror={showError} />
        </div>
      {/if}
    {/key}
  </main>
</div>

{#if dialog?.mode === 'create'}
  <NewContextDialog onclose={closeCreate} onerror={showError} />
{:else if dialog?.mode === 'edit'}
  <EditContextDialog context={dialog.context} onclose={() => { dialog = null; }} />
{/if}

<style>
  .contexts-page { width: min(100%, var(--page-column)); min-width: 0; margin-inline: auto; padding: var(--page-pad-y) var(--page-pad-x) 48px; }
  .load-warning { margin-bottom: var(--s-6); }
  .context-main { display: grid; }
  .context-content { grid-area: 1 / 1; min-width: 0; container: context-page / inline-size; }

  .context-header { display: flex; flex-wrap: wrap; align-items: flex-end; justify-content: space-between; gap: var(--s-2) var(--s-6); margin: var(--native-chrome-below-clearance, 0px) 0 var(--s-4); }
  .context-heading { min-width: 0; }
  .title-line { display: flex; align-items: center; gap: 6px; min-width: 0; }
  .title-line h2 { min-width: 0; overflow-wrap: anywhere; }
  .title-line .icon-btn { flex: 0 0 auto; margin-block: -4px; }


  .ctx-chips { display: none; }
  :global(.app[data-compact-nav='true']) .ctx-chips { display: flex; gap: var(--s-2); margin: 0 calc(-1 * var(--page-pad-x)) var(--s-4); padding: 2px var(--page-pad-x); overflow-x: auto; scrollbar-width: none; }
  .ctx-chip { display: inline-flex; flex: 0 0 auto; align-items: center; gap: 5px; max-width: 240px; min-height: 36px; padding: 0 14px; overflow: hidden; border: 1px solid var(--line-strong); border-radius: var(--r-full); background: transparent; color: var(--ink-soft); font-size: var(--fs-body); font-weight: 500; text-overflow: ellipsis; white-space: nowrap; }
  .ctx-chip.active { border-color: var(--ink); background: var(--ink); color: var(--paper); }
  .ctx-chip-add { border-style: dashed; color: var(--ink-mute); }
  :global(.app[data-android='true']) .ctx-chip { min-height: 44px; }

  /* Android styles written for the older header split it into loose items. */
  :global(.app[data-android='true']) .context-header > .context-heading { display: block; width: 100%; }
  :global(.app[data-android='true']) .context-header .title-line h2 { flex: 0 1 auto; }
</style>
