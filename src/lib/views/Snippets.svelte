<script lang="ts">
  import { formatIpcError } from '../errors';
  import { onMount, tick } from 'svelte';
  import { emit, invoke, listen } from '../tauri';
  import { appStore, fetchSnippets, cancelSnippetsFetch, type Snippet } from '../stores';
  import { motionMs } from '../motion';
  import Callout from '../components/Callout.svelte';
  import EmptyState from '../components/EmptyState.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import './listPage.css';
  import type { SortKey } from './snippets/helpers';
  import SnippetToolbar from './snippets/SnippetToolbar.svelte';
  import SnippetList from './snippets/SnippetList.svelte';
  import SnippetInspector from './snippets/SnippetInspector.svelte';
  import SnippetModal from './snippets/SnippetModal.svelte';

  let search = $state('');
  let debouncedSearch = $state('');
  let sort = $state<SortKey>('newest');
  let selected = $state<Snippet | null>(null);
  let modal = $state<{ mode: 'add' | 'edit'; snippet?: Snippet } | null>(null);
  let deleteTarget = $state<number | null>(null);
  let inspectorDir = $state<1 | -1>(1);
  let leavingIds = $state<Set<number>>(new Set());

  $effect(() => {
    const currentSearch = search;
    const timer = window.setTimeout(() => { debouncedSearch = currentSearch; }, 120);
    return () => window.clearTimeout(timer);
  });
  const sorted = $derived.by(() => {
    const list = [...appStore.snippets];
    if (sort === 'newest')    list.sort((a, b) => b.created_at.localeCompare(a.created_at));
    if (sort === 'oldest')    list.sort((a, b) => a.created_at.localeCompare(b.created_at));
    if (sort === 'alpha')     list.sort((a, b) => a.trigger.localeCompare(b.trigger));
    if (sort === 'most_used') list.sort((a, b) => b.use_count - a.use_count);
    return list;
  });
  const filtered = $derived.by(() => {
    const q = debouncedSearch.toLowerCase();
    return q
      ? sorted.filter(s =>
          s.trigger.toLowerCase().includes(q) || s.expansion.toLowerCase().includes(q)
        )
      : sorted;
  });
  const visibleFiltered = $derived(filtered.filter((snippet) => !leavingIds.has(snippet.id)));

  onMount(() => {
    fetchSnippets();
    let mounted = true;
    let stop: (() => void) | undefined;
    void listen('verenu:snippets-updated', () => { void fetchSnippets(); }).then((unlisten) => {
      if (mounted) stop = unlisten;
      else unlisten();
    }).catch(() => {});
    return () => { mounted = false; stop?.(); };
  });

  function selectRow(s: Snippet) {
    if (selected?.id === s.id) {
      inspectorDir = -1;
      selected = null;
    } else {
      inspectorDir = 1;
      selected = s;
    }
    deleteTarget = null;
  }

  function openAdd() {
    modal = { mode: 'add' };
  }

  function openEdit(s: Snippet) {
    modal = { mode: 'edit', snippet: s };
  }

  function closeModal() { modal = null; }

  function upsertSnippet(snippet: Snippet) {
    cancelSnippetsFetch();
    const next = appStore.snippets.filter((entry) => entry.id !== snippet.id);
    appStore.snippets = [snippet, ...next];
  }

  function handleSaved(snippet: Snippet) {
    upsertSnippet(snippet);
    selected = snippet;
  }

  async function confirmDelete(id: number) {
    if (deleteTarget === id) {
      try {
        if (leavingIds.has(id)) return;
        if (selected?.id === id) {
          inspectorDir = -1;
          selected = null;
          await tick();
        }
        leavingIds = new Set(leavingIds).add(id);
        window.setTimeout(async () => {
          try {
            await invoke('remove_snippet', { id });
            cancelSnippetsFetch();
            appStore.snippets = appStore.snippets.filter((entry) => entry.id !== id);
          } catch (err) {
            console.error(err);
            await emit('verenu:error', formatIpcError(err, 'Could not delete this snippet'));
          } finally {
            const nextLeaving = new Set(leavingIds);
            nextLeaving.delete(id);
            leavingIds = nextLeaving;
          }
        }, motionMs(200));
      } catch (err) { console.error(err); }
      deleteTarget = null;
    } else {
      deleteTarget = id;
    }
  }

  function handleKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape' && !modal) {
      selected = null;
      deleteTarget = null;
    }
  }
</script>

<svelte:window onkeydown={handleKeydown} />

<div class="content-inner list-page">
  <PageHeader title="Snippets" description="Say a short phrase and Verenu writes the full text for you." titleClass="page-h" />
  {#if appStore.snippetsFetchStatus === 'error' && appStore.snippets.length > 0}
    <div class="page-notice"><Callout severity="error" action={{ label: 'Try again', onclick: () => { void fetchSnippets(); } }}>{appStore.snippetsFetchError || 'Could not load your snippets. Try again.'}</Callout></div>
  {/if}

  <SnippetToolbar bind:search bind:sort onNew={openAdd} />

  {#if appStore.snippetsFetchStatus === 'loading' && appStore.snippets.length === 0}
    <p class="fetch-status" role="status" aria-live="polite">Loading your snippets…</p>
  {:else if appStore.snippetsFetchStatus === 'error' && appStore.snippets.length === 0}
    <div class="ui-card" role="alert">
      <EmptyState icon="warning" title="Could not load your snippets" description={appStore.snippetsFetchError || 'Try again.'}>
        {#snippet actions()}<button type="button" class="btn-ghost btn-compact" onclick={() => fetchSnippets()}>Try again</button>{/snippet}
      </EmptyState>
    </div>
  {:else if appStore.snippets.length === 0}
    <div class="ui-card"><EmptyState icon="scissors" title="No snippets yet" description="Add one for text you write often, such as your address or a sign-off." /></div>
  {:else}
    <div class="list-layout">
      <SnippetList {filtered} {visibleFiltered} {search} selectedId={selected?.id ?? null} onSelect={selectRow} onClearSearch={() => { search = ''; }} />
      <SnippetInspector {selected} {inspectorDir} {deleteTarget} onEdit={openEdit} onDelete={confirmDelete} />
    </div>
  {/if}
</div>

{#if modal}
  <SnippetModal mode={modal.mode} snippet={modal.snippet} onClose={closeModal} onSaved={handleSaved} />
{/if}

<style>
  .content-inner { width: min(100%, var(--page-max)); min-width: 0; margin-inline: auto; padding: var(--page-pad-y) var(--page-pad-x) 36px; }
</style>
