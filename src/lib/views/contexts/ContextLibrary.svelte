<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import { invoke, listen } from '../../tauri';
  import type { Context, DictionaryEntry, Snippet } from '../../stores';
  import { contextsStore, EVERYWHERE_ID } from '../../contextsStore.svelte';
  import {
    dictionaryEntryId, moveContextDictionaryEntry, normalizeContextDictionary, removeContextDictionaryEntry,
    shouldRefreshContextDictionary, type DictionaryUpdatedPayload,
  } from '../../contextDictionary';
  import { classifyIpcError } from '../../errors';
  import { directionFromOrder, MOTION_MS, MOTION_PX, motionMs, motionPx, pageSwap, popoverPop } from '../../motion';
  import { portal } from '../../portal';
  import Dialog from '../../components/Dialog.svelte';
  import Icon from '../../components/Icon.svelte';
  import { phone } from '../../phone/phone.svelte';
  import Tabs from '../../components/Tabs.svelte';
  import DictionaryModal from '../dictionary/DictionaryModal.svelte';
  import SnippetModal from '../snippets/SnippetModal.svelte';
  import { confidenceLabel } from '../dictionary/helpers';

  let { context, onerror }: {
    context: Context;
    onerror: (message: string) => void;
  } = $props();

  type Tab = 'vocabulary' | 'snippets';
  type Kind = 'dictionary' | 'snippet';
  const ORDER: Tab[] = ['vocabulary', 'snippets'];
  const PAGE = 50;

  // The page is rebuilt for each group, so these never change while it is open.
  const contextId = untrack(() => context.id);
  const isEverywhere = contextId === EVERYWHERE_ID;

  let dictionary = $state<DictionaryEntry[]>([]);
  let snippets = $state<Snippet[]>([]);
  let loading = $state(true);
  let loadedOnce = $state(false);
  let tab = $state<Tab>('vocabulary');
  let dir = $state<1 | -1>(1);
  let search = $state('');
  let limit = $state(PAGE);
  let showInherited = $state(false);
  let searchEl = $state<HTMLInputElement | null>(null);

  const q = $derived(search.trim().toLowerCase());
  const newest = <T extends { created_at: string }>(list: T[]) => list.sort((a, b) => b.created_at.localeCompare(a.created_at));
  const terms = $derived(newest(dictionary.filter((entry) => !q || entry.term.toLowerCase().includes(q) || (entry.mistake ?? '').toLowerCase().includes(q))));
  const phrases = $derived(newest(snippets.filter((snippet) => !q || snippet.trigger.toLowerCase().includes(q) || snippet.expansion.toLowerCase().includes(q))));
  const own = $derived({ vocabulary: terms.filter((entry) => entry.assigned_to_context !== false), snippets: phrases.filter((snippet) => snippet.assigned_to_context !== false) });
  const inherited = $derived({ vocabulary: terms.filter((entry) => entry.assigned_to_context === false), snippets: phrases.filter((snippet) => snippet.assigned_to_context === false) });
  const listInherited = $derived(showInherited || Boolean(q));
  // A short list is faster to read than to search.
  const canSearch = $derived(Boolean(q) || (loadedOnce && (tab === 'vocabulary' ? dictionary : snippets).length > 8));

  let token = 0;
  async function load() {
    const current = ++token;
    menuArmed = false;
    loading = true;
    try {
      const [words, saved] = await Promise.all([
        invoke<unknown>('get_context_dictionary', { contextId }),
        invoke<Snippet[]>('get_context_snippets', { contextId }),
      ]);
      if (current !== token) return;
      const nextWords = normalizeContextDictionary(words, contextId);
      const nextSnippets = saved ?? [];
      // A menu may point at a row that just moved or left, so it only survives a load that changed nothing.
      if (menu && (JSON.stringify(nextWords) !== JSON.stringify(dictionary) || JSON.stringify(nextSnippets) !== JSON.stringify(snippets))) closeMenu();
      dictionary = nextWords;
      snippets = nextSnippets;
      loadedOnce = true;
    } catch (error) {
      if (current !== token) return;
      closeMenu();
      onerror(classifyIpcError(error).message);
    } finally {
      if (current === token) loading = false;
    }
  }

  onMount(() => {
    let mounted = true;
    const stops: Array<() => void> = [];
    const reload = () => { void load(); };
    const refresh = (event: { payload: DictionaryUpdatedPayload }) => { if (shouldRefreshContextDictionary(event.payload, contextId)) reload(); };
    const registrations = [
      listen('verenu:context-updated', () => closeMenu()),
      listen('verenu:snippets-updated', reload),
      listen<DictionaryUpdatedPayload>('verenu:dictionary-updated', refresh),
      listen<DictionaryUpdatedPayload>('verenu:dictionary-entry-rejected', refresh),
      listen<{ tables?: string[] }>('verenu:sync-data-changed', (event) => {
        if ((event.payload?.tables ?? []).some((table) => table === 'dictionary' || table === 'dictionary_corrections')) reload();
      }),
      listen('verenu:agent-contexts-changed', reload),
    ];
    for (const registration of registrations) {
      void registration.then((stop) => { if (mounted) stops.push(stop); else stop(); }).catch(() => {});
    }
    reload();
    return () => { mounted = false; token++; for (const stop of stops) stop(); };
  });

  function selectTab(next: Tab) {
    if (next === tab) return;
    dir = directionFromOrder(tab, next, ORDER);
    tab = next;
    search = '';
    limit = PAGE;
    showInherited = false;
    closeMenu();
  }

  // ---- Row menu ----
  let menu = $state<{ kind: Kind; id: number; top: number; above: number; right: number } | null>(null);
  let menuArmed = $state(false);
  let menuMove = $state(false);
  let menuTrigger: HTMLElement | null = null;
  let section = $state<HTMLElement | null>(null);

  const menuEntry = $derived(menu?.kind === 'dictionary' ? dictionary.find((entry) => dictionaryEntryId(entry) === menu?.id) ?? null : null);
  const menuSnippet = $derived(menu?.kind === 'snippet' ? snippets.find((snippet) => snippet.id === menu?.id) ?? null : null);
  const moveTargets = $derived(contextsStore.contexts.filter((item) => item.id !== contextId));

  function closeMenu(refocus = false) {
    if (!menu) return;
    menu = null;
    menuArmed = false;
    menuMove = false;
    if (refocus && menuTrigger?.isConnected) menuTrigger.focus({ preventScroll: true });
  }

  function toggleMenu(kind: Kind, id: number, trigger: HTMLElement | null) {
    if (menu?.kind === kind && menu.id === id) { closeMenu(); return; }
    if (!trigger) return;
    const rect = trigger.getBoundingClientRect();
    menuTrigger = trigger;
    menuArmed = false;
    menuMove = false;
    menu = { kind, id, top: rect.bottom + 4, above: rect.top - 4, right: window.innerWidth - rect.right };
  }

  function onrowclick(edit: () => void, event: MouseEvent) {
    if (event.target instanceof Element && event.target.closest('button')) return;
    if (window.getSelection()?.toString()) return;
    closeMenu();
    edit();
  }

  function placeMenu(node: HTMLElement, above: number) {
    const fit = () => {
      const top = menu?.top ?? 0;
      node.style.top = `${Math.max(8, top + node.offsetHeight > window.innerHeight - 8 ? above - node.offsetHeight : top)}px`;
    };
    fit();
    node.querySelector<HTMLElement>('[role="menuitem"]')?.focus({ preventScroll: true });
    const observer = new ResizeObserver(fit);
    observer.observe(node);
    return { destroy: () => observer.disconnect() };
  }

  async function showMove(on: boolean) {
    menuMove = on;
    await tick();
    document.querySelector<HTMLElement>('.row-menu-fixed [role="menuitem"], .row-actions .ph-option')?.focus({ preventScroll: true });
  }

  function onmenukeydown(event: KeyboardEvent) {
    if (event.key === 'Tab') { closeMenu(true); return; }
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    const items = Array.from((event.currentTarget as HTMLElement).querySelectorAll<HTMLElement>('[role="menuitem"]:not(:disabled)'));
    items[(items.indexOf(document.activeElement as HTMLElement) + step + items.length) % items.length]?.focus();
  }

  $effect(() => {
    // On a phone the actions are a sheet, which closes itself and does not depend on where the row is.
    if (!menu || phone.on) return;
    const onpointerdown = (event: Event) => {
      if (event.target instanceof Element && event.target.closest('.item-kebab, .row-menu-fixed')) return;
      closeMenu();
    };
    // The menu does not follow its row, so it closes once a scroll has moved the row.
    const onscroll = (event: Event) => {
      if (event.target instanceof Element && event.target.closest('.row-menu-fixed')) return;
      if (!menu || !menuTrigger || Math.abs(menuTrigger.getBoundingClientRect().bottom + 4 - menu.top) > 1) closeMenu();
    };
    window.addEventListener('pointerdown', onpointerdown);
    window.addEventListener('scroll', onscroll, { capture: true, passive: true });
    return () => {
      window.removeEventListener('pointerdown', onpointerdown);
      window.removeEventListener('scroll', onscroll, { capture: true });
    };
  });

  /** A changed page moves the row the menu belongs to. */
  export function dismissMenu() { closeMenu(); }

  async function moveItem(targetId: number) {
    try {
      await leaveRow(async () => {
        if (menuEntry) await moveContextDictionaryEntry(menuEntry, contextId, targetId);
        else if (menuSnippet) await invoke('move_snippet_context_assignment', { sourceId: contextId, targetId, snippetId: menuSnippet.id });
      });
    } catch (error) {
      closeMenu();
      onerror(classifyIpcError(error).message);
    }
  }

  /** Moving or deleting takes the focused row away, so the row that takes its place gets the focus. */
  async function leaveRow(work: () => Promise<unknown>) {
    const at = Array.from(section?.querySelectorAll('.item-kebab') ?? []).indexOf(menuTrigger as Element);
    await work();
    closeMenu();
    await load();
    await tick();
    const left = section?.querySelectorAll<HTMLElement>('.item-kebab');
    (left?.[Math.min(Math.max(at, 0), left.length - 1)] ?? section?.querySelector<HTMLElement>('.library-add'))?.focus({ preventScroll: true });
  }

  async function deleteItem() {
    if (loading) return;
    if (!menuArmed) { menuArmed = true; return; }
    try {
      await leaveRow(async () => {
        if (menuEntry) await removeContextDictionaryEntry(menuEntry, contextId);
        else if (menuSnippet) await invoke('remove_snippet', { id: menuSnippet.id });
      });
    } catch (error) {
      closeMenu();
      onerror(classifyIpcError(error).message);
    }
  }

  // ---- Add and edit ----
  let modal = $state<Tab | null>(null);
  let editEntry = $state<DictionaryEntry | null>(null);
  let editSnippet = $state<Snippet | null>(null);

  export function openAdd() {
    editEntry = null;
    editSnippet = null;
    modal = tab;
  }

  function openEntry(entry: DictionaryEntry) {
    closeMenu(true);
    editEntry = entry.inherited_from_everywhere && !isEverywhere
      ? { ...entry, mistake: (entry.context_corrections ?? []).map((correction) => correction.mistake).join(', ') || null }
      : entry;
    modal = 'vocabulary';
  }

  function openSnippet(snippet: Snippet) {
    closeMenu(true);
    editSnippet = snippet;
    modal = 'snippets';
  }

  function entrySaved(entry: DictionaryEntry) {
    dictionary = [entry, ...dictionary.filter((item) => dictionaryEntryId(item) !== dictionaryEntryId(entry))];
    void load();
  }

  async function snippetSaved(snippet: Snippet) {
    snippets = [snippet, ...snippets.filter((item) => item.id !== snippet.id)];
    try {
      if (!isEverywhere) await invoke('set_snippet_context_assignment', { contextId, snippetId: snippet.id, assigned: true });
      await load();
    } catch (error) {
      onerror(classifyIpcError(error).message);
    }
  }
</script>

<svelte:window onkeydown={(event) => { if (event.key === 'Escape' && menu && !phone.on) { event.preventDefault(); closeMenu(true); } }} onresize={() => { if (!phone.on) closeMenu(); }} />

{#snippet kebab(kind: Kind, id: number, label: string)}
  <button type="button" class="icon-btn item-kebab" aria-label={`More actions for ${label}`} aria-haspopup={phone.on ? 'dialog' : 'menu'} aria-expanded={menu?.kind === kind && menu.id === id} onclick={(event) => toggleMenu(kind, id, event.currentTarget)}><Icon name="moreVertical" size={15} /></button>
{/snippet}

{#snippet termRow(entry: DictionaryEntry, fromEverywhere: boolean)}
  <!-- For the keyboard, Edit is the first item in the row's menu. -->
  <div class="item-row" role="presentation" class:inherited-only={fromEverywhere} onclick={(event) => { if (!fromEverywhere) onrowclick(() => openEntry(entry), event); }}>
    <span class="item-main">
      <span class="item-term" dir="auto">{entry.term}</span>
      {#if entry.auto_learned}<span class="ui-badge" title="Verenu added this after you corrected it">Learned</span>{/if}
      {#if entry.mistake}<span class="item-detail" dir="auto">often heard as "{entry.mistake}"</span>{/if}
    </span>
    <span class="item-meta">
      {#if entry.correction_count > 0}<span title={entry.auto_learned ? confidenceLabel(entry.confidence_tier) : undefined}>Fixed {entry.correction_count === 1 ? 'once' : `${entry.correction_count} times`}</span>{/if}
    </span>
    {#if fromEverywhere}<button type="button" class="btn-quiet btn-compact item-customize" aria-label={`Customize ${entry.term} here`} onclick={() => openEntry(entry)}>Customize here</button>
    {:else}{@render kebab('dictionary', dictionaryEntryId(entry), entry.term)}{/if}
  </div>
{/snippet}

{#snippet snippetRow(snippet: Snippet)}
  <div class="item-row" role="presentation" class:inherited-only={snippet.inherited_from_everywhere} onclick={(event) => { if (!snippet.inherited_from_everywhere) onrowclick(() => openSnippet(snippet), event); }}>
    <span class="item-main snippet-main">
      <span class="item-term" dir="auto">{snippet.trigger}</span>
      <span class="item-detail" dir="auto">{snippet.expansion}</span>
    </span>
    <span class="item-meta">
      {#if snippet.instructions?.trim()}<span title={snippet.instructions}>With instructions</span>{/if}
      <span>{snippet.use_count === 0 ? 'Not used yet' : snippet.use_count === 1 ? 'Used once' : `Used ${snippet.use_count} times`}</span>
    </span>
    {#if !snippet.inherited_from_everywhere}{@render kebab('snippet', snippet.id, snippet.trigger)}{/if}
  </div>
{/snippet}

<section bind:this={section} class="ui-group library" aria-label="Vocabulary and snippets">
  <div class="library-head">
    <Tabs value={tab} label="Vocabulary and snippets" controls={`context-panel-${tab}`} onchange={selectTab}
      tabs={[{ value: 'vocabulary', label: 'Vocabulary' }, { value: 'snippets', label: 'Snippets' }]} />
    <button class="btn-quiet btn-compact library-add" type="button" onclick={openAdd}><Icon name="plus" size={14} />{tab === 'vocabulary' ? 'Add word' : 'Add snippet'}</button>
  </div>

  {#if canSearch}
    <div class="library-search">
      <Icon name="search" size={14} />
      <input bind:this={searchEl} class="ui-input ui-input--dense" type="text" placeholder="Search" bind:value={search} aria-label="Search this context group" oninput={() => { limit = PAGE; closeMenu(); }} />
      {#if search}<button class="icon-btn clear" type="button" aria-label="Clear search" onclick={() => { search = ''; searchEl?.focus(); }}><Icon name="close" size={13} /></button>{/if}
    </div>
  {/if}

  {#key tab}
    <div class="tab-panel" class:is-refreshing={loading} role="tabpanel" id="context-panel-{tab}" aria-label={tab === 'vocabulary' ? 'Vocabulary' : 'Snippets'}
      in:pageSwap={{ axis: 'x', distance: dir * motionPx(MOTION_PX.page), duration: motionMs(MOTION_MS.base) }}>
      {#if loading && !loadedOnce}
        <div class="context-loading" role="status">Loading this context group…</div>
      {:else}
        {#if own[tab].length > 0}
          <div class="item-list">
            {#if tab === 'vocabulary'}{#each own.vocabulary.slice(0, limit) as entry (entry.id)}{@render termRow(entry, false)}{/each}
            {:else}{#each own.snippets.slice(0, limit) as snippet (snippet.id)}{@render snippetRow(snippet)}{/each}{/if}
            {#if own[tab].length > limit}<button type="button" class="btn-quiet more" onclick={() => { limit += PAGE * 2; }}>Show {Math.min(PAGE * 2, own[tab].length - limit)} more of {own[tab].length.toLocaleString()}</button>{/if}
          </div>
        {:else if q}
          {#if inherited[tab].length === 0}
            <p class="section-empty">No matches.</p>
          {/if}
        {:else}
          <p class="section-empty">{tab === 'vocabulary' ? 'Names and terms Verenu should spell your way.' : 'Say a short phrase, get the full text.'}</p>
        {/if}

        {#if inherited[tab].length > 0}
          <button type="button" class="inherited-toggle" aria-expanded={listInherited} disabled={Boolean(q)} onclick={() => { showInherited = !showInherited; }}>
            <Icon name="chevronRight" size={14} />
            {q ? 'From Everywhere' : `${inherited[tab].length.toLocaleString()}${own[tab].length > 0 ? ' more' : ''} from Everywhere`}
          </button>
          {#if listInherited}
            <div class="item-list" in:pageSwap={{ axis: 'y', distance: -motionPx(MOTION_PX.nudge), duration: motionMs(MOTION_MS.fast) }}>
              {#if tab === 'vocabulary'}{#each inherited.vocabulary.slice(0, limit) as entry (entry.id)}{@render termRow(entry, true)}{/each}
              {:else}{#each inherited.snippets.slice(0, limit) as snippet (snippet.id)}{@render snippetRow(snippet)}{/each}{/if}
              {#if inherited[tab].length > limit}<button type="button" class="btn-quiet more" onclick={() => { limit += PAGE * 2; }}>Show more</button>{/if}
            </div>
          {/if}
        {/if}
      {/if}
    </div>
  {/key}
</section>

{#if phone.on && menu && (menuEntry || menuSnippet)}
  <Dialog title={menuMove ? 'Move to' : menuEntry?.term ?? menuSnippet?.trigger ?? ''} onclose={() => { if (menuMove) void showMove(false); else closeMenu(true); }}>
    <div class="ph-options row-actions">
      {#if menuMove}
        {#each moveTargets as target (target.id)}<button type="button" class="ph-option" onclick={() => void moveItem(target.id)}><span>{target.name}</span></button>{/each}
      {:else}
        <button type="button" class="ph-option" onclick={() => { if (menuEntry) openEntry(menuEntry); else if (menuSnippet) openSnippet(menuSnippet); }}><Icon name="pencil" size={22} /><span>Edit</span></button>
        {#if moveTargets.length > 0}<button type="button" class="ph-option" onclick={() => { menuArmed = false; void showMove(true); }}><Icon name="layers" size={22} /><span>Move to another group</span><Icon name="chevronRight" size={18} /></button>{/if}
        <button type="button" class="ph-option danger" class:armed={menuArmed} disabled={loading} onclick={() => void deleteItem()}>
          <Icon name="trash" size={22} /><span>{menuArmed ? 'Tap again to delete it' : menuEntry?.inherited_from_everywhere ? 'Clear local override' : 'Delete'}</span>
        </button>
      {/if}
    </div>
  </Dialog>
{:else if menu && (menuEntry || menuSnippet)}
  <div class="ui-dropdown-menu ui-dropdown-menu--padded row-menu-fixed" use:portal use:placeMenu={menu.above} role="menu" tabindex="-1" aria-label="Actions" style:right="{menu.right}px" onkeydown={onmenukeydown} transition:popoverPop>
    {#if menuMove}
      <button class="ui-dropdown-option" type="button" role="menuitem" onclick={() => void showMove(false)}><Icon name="chevronLeft" size={13} />Back</button>
      <div class="menu-move" role="group" aria-label="Move to context group">
        {#each moveTargets as target (target.id)}<button class="ui-dropdown-option" type="button" role="menuitem" title={target.name} onclick={() => void moveItem(target.id)}>{target.name}</button>{/each}
      </div>
    {:else}
      <button class="ui-dropdown-option" type="button" role="menuitem" onclick={() => { if (menuEntry) openEntry(menuEntry); else if (menuSnippet) openSnippet(menuSnippet); }}>Edit</button>
      {#if moveTargets.length > 0}<button class="ui-dropdown-option" type="button" role="menuitem" onclick={() => void showMove(true)}>Move to…</button>{/if}
      <button class="ui-dropdown-option menu-delete" class:is-armed={menuArmed} type="button" role="menuitem" disabled={loading} onclick={() => void deleteItem()}>
        {menuArmed ? 'Confirm delete' : menuEntry?.inherited_from_everywhere ? 'Clear local override' : 'Delete'}
      </button>
    {/if}
  </div>
{/if}

{#if modal === 'vocabulary'}
  <DictionaryModal mode={editEntry ? 'edit' : 'add'} entry={editEntry ?? undefined} {contextId} contextScoped={!isEverywhere} onClose={() => { modal = null; }} onSaved={entrySaved} onGoToSnippets={() => { modal = 'snippets'; }} />
{:else if modal === 'snippets'}
  <SnippetModal mode={editSnippet ? 'edit' : 'add'} snippet={editSnippet ?? undefined} {contextId} onClose={() => { modal = null; }} onSaved={(snippet) => void snippetSaved(snippet)} />
{/if}

<style>
  .library { margin-top: 40px; container: context-library / inline-size; }
  .library-head { position: relative; }
  .library-add { position: absolute; top: 2px; right: -10px; }
  .library-search { position: relative; display: flex; align-items: center; margin-top: var(--s-3); color: var(--ink-faint); }
  .library-search > :global(svg) { position: absolute; left: 10px; pointer-events: none; }
  .library-search input { width: 100%; min-width: 0; height: 32px; padding-inline: 32px 30px; }
  .clear { position: absolute; right: 4px; width: 24px; height: 24px; }

  .tab-panel { min-height: 160px; }
  .section-empty { margin: var(--s-5) 0; color: var(--ink-mute); font-size: var(--fs-body); }
  .context-loading { padding: 56px 24px; color: var(--ink-mute); font-size: var(--fs-small); text-align: center; animation: context-late 200ms 250ms both; }
  @keyframes context-late { from { opacity: 0; } }

  .item-row { position: relative; display: flex; align-items: center; gap: var(--s-3); min-height: 48px; margin: 0 calc(-1 * var(--s-2)); padding: 8px 0 8px var(--s-2); border-radius: var(--r-sm); content-visibility: auto; contain-intrinsic-size: auto 48px; }
  .item-row:not(.inherited-only) { cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  .item-row:not(.inherited-only):hover { background: var(--control-hover); }
  /* A filled line. Borders and shadows on this many rows make WebKit drop frames. */
  .item-row + .item-row::before { position: absolute; inset: 0 var(--s-2) auto; height: 1px; background: var(--line-soft); content: ''; }
  .item-main { display: flex; flex: 1 1 auto; flex-wrap: wrap; align-items: center; gap: 2px 10px; min-width: 0; }
  .item-term { color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; line-height: 1.45; overflow-wrap: anywhere; }
  .item-detail { min-width: 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; overflow-wrap: anywhere; }
  .snippet-main { display: grid; grid-template-columns: minmax(100px, 0.5fr) minmax(0, 1fr); }
  .snippet-main .item-detail { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .item-meta { display: flex; flex: 0 0 auto; gap: var(--s-4); color: var(--ink-mute); font-size: var(--fs-small); font-variant-numeric: tabular-nums; white-space: nowrap; }
  .item-kebab { flex: 0 0 auto; }
  .more { width: 100%; min-height: 44px; border-radius: 0; box-shadow: inset 0 1px 0 var(--line-soft); }

  .inherited-toggle { display: inline-flex; align-items: center; gap: 6px; min-height: 32px; margin: var(--s-3) 0 0; padding: 0 2px; border: 0; background: transparent; color: var(--ink-mute); font-size: var(--fs-small); font-weight: 500; cursor: pointer; transition: color var(--ui-duration-fast) var(--ui-ease-out); }
  .inherited-toggle:hover { color: var(--ink-strong); }
  .inherited-toggle:disabled { cursor: default; color: var(--ink-mute); }
  .inherited-toggle:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; border-radius: 4px; }
  .inherited-toggle :global(svg) { transition: transform var(--ui-duration-fast) var(--ui-ease-out); }
  .inherited-toggle[aria-expanded='true'] :global(svg) { transform: rotate(90deg); }
  .inherited-toggle + .item-list { margin-top: var(--s-1); }

  .row-menu-fixed { position: fixed; z-index: 60; width: max-content; min-width: 168px; max-width: min(280px, calc(100vw - 24px)); max-height: min(320px, calc(100vh - 16px)); }
  .row-menu-fixed .ui-dropdown-option { display: flex; align-items: center; gap: 6px; }
  .menu-delete.is-armed { background: var(--danger-bg); color: var(--danger); }
  .menu-move { display: flex; flex-direction: column; gap: 2px; min-height: 0; overflow-y: auto; }
  .menu-move .ui-dropdown-option { display: block; }

  @container context-library (max-width: 560px) {
    .item-row { flex-wrap: wrap; row-gap: 2px; padding-block: 10px; }
    .item-main { flex: 1 1 0; flex-direction: column; align-items: flex-start; }
    .snippet-main { display: flex; }
    .snippet-main .item-detail { max-width: 100%; }
    .item-meta { order: 3; flex: 1 0 100%; font-size: var(--fs-caption); }
  }
  @media (prefers-reduced-motion: reduce) { .context-loading { animation-delay: 0ms; } }
</style>
