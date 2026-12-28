<script lang="ts">
  import { onMount } from 'svelte';
  import type { AppMapping } from '../appMappings';
  import AppIcon from '../components/AppIcon.svelte';
  import Callout from '../components/Callout.svelte';
  import ContextIcon from '../components/ContextIcon.svelte';
  import Icon from '../components/Icon.svelte';
  import SiteIcon from '../components/SiteIcon.svelte';
  import { splitModelId } from '../components/settings/models';
  import { appLabel, contextsStore, EVERYWHERE_ID, loadContexts, loadInstalledApps, loadStyleDefaults, orderedContexts } from '../contextsStore.svelte';
  import { everywhereStyle, groupStyle, readsInstructions } from '../contextStyle';
  import { classifyIpcError, formatIpcError } from '../errors';
  import type { ToneId } from '../settings';
  import { appStore, type Context } from '../stores';
  import { openCleanupPromptEditor } from '../stores.svelte';
  import { cleanupName, toneName, writtenExample } from '../styleExamples';
  import { emit, invoke, listen } from '../tauri';
  import ContextLibrary from '../views/contexts/ContextLibrary.svelte';
  import EditContextDialog from '../views/contexts/EditContextDialog.svelte';
  import NewContextDialog from '../views/contexts/NewContextDialog.svelte';
  import WhatItChanges from '../views/contexts/WhatItChanges.svelte';
  import WhereItApplies from '../views/contexts/WhereItApplies.svelte';
  import { haptic } from './native';
  import { phone } from './phone.svelte';
  import PhoneStack from './PhoneStack.svelte';

  const MAX_USER_CONTEXTS = 200;
  const TILES = 3;

  const contexts = $derived(orderedContexts(contextsStore.contexts));
  const everywhere = $derived(contexts.find((context) => context.is_everywhere) ?? null);
  const base = $derived(everywhereStyle(everywhere, contextsStore.defaults));
  const known = $derived(phone.group !== null && contexts.some((context) => context.id === phone.group));
  /** Side by side there is always a page, so Everywhere fills in until someone picks a group. */
  const open = $derived(known ? phone.group : phone.wide ? (everywhere?.id ?? null) : null);

  let error = $state('');
  let mappings = $state<AppMapping[]>([]);
  let dialog = $state<{ mode: 'create' } | { mode: 'edit'; context: Context } | null>(null);
  let library = $state<ContextLibrary | null>(null);
  let where = $state<WhereItApplies | null>(null);

  function styleOf(context: Context) {
    return context.is_everywhere ? base : groupStyle(context, base);
  }
  function sample(context: Context): string {
    const style = styleOf(context);
    return writtenExample(style.cleanup, style.tone);
  }
  function line(context: Context): string {
    const style = styleOf(context);
    return readsInstructions(style.cleanup) ? `${cleanupName(style.cleanup)}, ${toneName(style.tone).toLowerCase()}` : style.cleanup === 'none' ? 'Cleanup off' : cleanupName(style.cleanup);
  }
  function places(context: Context) {
    return [
      ...contextsStore.targets.filter((target) => target.context_id === context.id).map((target) => ({ key: `a${target.id}`, app: target.executable, label: appLabel(target.executable, target.app_name) })),
      ...contextsStore.websites.filter((site) => site.context_id === context.id).map((site) => ({ key: `w${site.id}`, app: null, label: site.domain })),
    ];
  }

  function show(id: number) {
    haptic('light');
    contextsStore.selectedId = id;
    phone.group = id;
  }

  function showError(message: string) {
    library?.dismissMenu();
    void emit('verenu:error', message);
  }

  function create() {
    haptic('light');
    if (contexts.filter((item) => !item.is_everywhere).length >= MAX_USER_CONTEXTS) showError('You have 200 context groups, which is the most Verenu keeps. Delete one to make room.');
    else dialog = { mode: 'create' };
  }

  async function editPrompt(event: MouseEvent, kind: 'cleanup' | 'tone') {
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    try {
      const modelId = await invoke<string | null>('get_setting', { key: 'cleanup_default_model' });
      const target = splitModelId(modelId ?? 'groq/openai/gpt-oss-20b');
      if (!target) throw new Error('Choose a cleanup model in Settings first.');
      openCleanupPromptEditor(target.provider, target.model, rect,
        kind === 'cleanup' ? base.cleanup as 'light' | 'medium' | 'high' : null, kind === 'tone' ? base.tone as ToneId : null);
    } catch (reason) { showError(formatIpcError(reason, 'Could not open the prompt editor')); }
  }

  onMount(() => {
    let mounted = true;
    let stop: (() => void) | null = null;
    void listen('verenu:context-updated', () => { void loadContexts(true).then(() => library?.dismissMenu()); })
      .then((unlisten) => { if (mounted) stop = unlisten; else unlisten(); }).catch(() => {});
    void loadContexts(true).then(() => { if (mounted && contextsStore.error) error = contextsStore.error; });
    void Promise.all([
      loadStyleDefaults(),
      loadInstalledApps(),
      invoke<AppMapping[] | null>('get_app_mappings').then((list) => { mappings = list ?? []; }),
    ]).catch((reason) => { if (mounted) error = classifyIpcError(reason).message; });
    return () => { mounted = false; stop?.(); };
  });

  // A new group opens as soon as it exists.
  let before = contextsStore.selectedId;
  $effect(() => {
    const selected = contextsStore.selectedId;
    if (selected !== before && dialog?.mode === 'create') phone.group = selected;
    before = selected;
  });

  $effect(() => {
    const request = contextsStore.modalRequest;
    if (!request) return;
    contextsStore.modalRequest = null;
    if (request.mode === 'create') { create(); return; }
    const target = contextsStore.contexts.find((item) => item.id === request.id);
    if (target) { show(target.id); dialog = { mode: 'edit', context: target }; }
  });
</script>

<PhoneStack tab="contexts" page={open} split={phone.wide} onclose={() => { phone.group = null; }}>
  {#snippet root()}
    <div class="ph-page">
      <header class="ph-head"><h1 class="ph-title">Groups</h1></header>
      {#if error}<Callout severity="error" onDismiss={() => { error = ''; }}>{error}</Callout>{/if}
      {#each contexts as context (context.id)}
        {@const used = places(context)}
        <button type="button" class="group" class:current={phone.wide && open === context.id} aria-current={phone.wide && open === context.id ? 'true' : undefined} onclick={() => show(context.id)}>
          <span class="group-head">
            {#if context.is_everywhere}<Icon name="globe" size={22} />{:else}<ContextIcon icon={context.icon} size={22} />{/if}
            <b dir="auto">{context.name}</b>
            {#if used.length}
              <span class="tiles" aria-label="Used in {used.length} {used.length === 1 ? 'place' : 'places'}">
                {#each used.slice(0, TILES) as place (place.key)}{#if place.app}<AppIcon exe={place.app} label={place.label} size={24} />{:else}<SiteIcon domain={place.label} size={24} />{/if}{/each}
                {#if used.length > TILES}<span class="rest">{used.length - TILES}</span>{/if}
              </span>
            {/if}
          </span>
          <span class="group-sample">{sample(context)}</span>
          <span class="group-line">{line(context)}</span>
        </button>
      {/each}
    </div>
  {/snippet}

  {#snippet detail(id: number)}
    {@const context = contexts.find((item) => item.id === id)}
    <div class="ph-page">
      {#if context}
        <header class="ph-head">
          <h1 class="ph-title" dir="auto">{context.name}</h1>
          <button type="button" class="ph-icon-btn" aria-label="Edit context group" aria-haspopup="dialog" onclick={() => { dialog = { mode: 'edit', context }; }}><Icon name="pencil" size={20} /></button>
        </header>
        {#if !appStore.cleanupEnabled}
          <Callout severity="info" title="Cleanup is turned off" action={{ label: 'Turn cleanup on', onclick: () => emit('open-flow:open-settings-section', 'text') }}>Your choices here are kept.</Callout>
        {/if}
        {#key sample(context)}<p class="live">{sample(context)}</p>{/key}
        <WhatItChanges {context} {mappings} onerror={showError}>
          {#if !context.is_everywhere}<WhereItApplies bind:this={where} {context} onerror={showError} />{/if}
        </WhatItChanges>
        <ContextLibrary bind:this={library} {context} onerror={showError} />
        {#if context.is_everywhere}
          <h2 class="ph-section">Prompts</h2>
          {#if readsInstructions(base.cleanup)}
            <button type="button" class="ph-row" onclick={(event) => void editPrompt(event, 'cleanup')}><span class="ph-row-label">{cleanupName(base.cleanup)} cleanup prompt</span><Icon name="chevronRight" size={18} /></button>
            <button type="button" class="ph-row" onclick={(event) => void editPrompt(event, 'tone')}><span class="ph-row-label">{toneName(base.tone)} tone instructions</span><Icon name="chevronRight" size={18} /></button>
          {:else}<p class="ph-empty">Turn cleanup on to edit its prompt.</p>{/if}
        {/if}
      {/if}
    </div>
  {/snippet}

  {#snippet rootTools()}
    <button type="button" class="dock-btn grow" aria-haspopup="dialog" onclick={create}><Icon name="plus" size={20} />New group</button>
  {/snippet}
  {#snippet pageTools()}
    {#if open !== null && open !== EVERYWHERE_ID && open !== everywhere?.id}
      <button type="button" class="dock-btn grow" aria-haspopup="dialog" onclick={() => { haptic('light'); where?.openAdd(); }}><Icon name="plus" size={20} />{phone.wide ? 'Add app' : 'Add app or website'}</button>
    {:else if !phone.wide}
      <button type="button" class="dock-btn grow" aria-haspopup="dialog" onclick={() => { haptic('light'); library?.openAdd(); }}><Icon name="plus" size={20} />Add a word or snippet</button>
    {/if}
  {/snippet}
</PhoneStack>

{#if dialog?.mode === 'create'}
  <NewContextDialog onclose={() => { dialog = null; }} onerror={showError} />
{:else if dialog?.mode === 'edit'}
  <EditContextDialog context={dialog.context} onclose={() => { dialog = null; }} />
{/if}

<style>
  .group { display: block; width: 100%; margin: 0; padding: 18px 0; border: 0; background: none; color: var(--ink); font: inherit; text-align: left; transition: opacity 160ms; }
  .group + .group { border-top: 1px solid var(--line); }
  .group:active { opacity: 0.55; }
  .group-head { display: flex; align-items: center; gap: 10px; font-size: 20px; letter-spacing: -0.015em; line-height: 1.3; }
  .group-head b { flex: 1; min-width: 0; overflow: hidden; font-weight: 600; text-overflow: ellipsis; white-space: nowrap; }
  .tiles { display: inline-flex; gap: 4px; }
  .rest { display: grid; place-items: center; min-width: 24px; height: 24px; border-radius: 7px; background: var(--s2); font-size: 12px; font-weight: 600; letter-spacing: 0; }
  .group-sample { display: block; margin: 10px 0 8px; color: var(--ink-soft); font-size: 17px; line-height: 1.45; }
  .group-line { color: var(--ink-mute); font-size: 14px; }
  .group.current .group-line { color: var(--ink); font-weight: 600; }
  .live { min-height: 102px; margin: 0; padding: 6px 0 8px; color: var(--ink); font-size: 22px; line-height: 1.42; letter-spacing: -0.015em; animation: live-in 220ms var(--ui-ease-out); text-wrap: pretty; }
  @keyframes live-in { from { opacity: 0.2; } }
</style>
