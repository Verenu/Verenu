<script lang="ts">
  import { formatIpcError } from '../errors';
  import { onMount, tick } from 'svelte';
  import { emit, invoke, listen } from '../tauri';
  import { motionMs } from '../motion';
  import { appStore, fetchDictionary, cancelDictionaryFetch, type DictionaryEntry } from '../stores';
  import Callout from '../components/Callout.svelte';
  import EmptyState from '../components/EmptyState.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import './listPage.css';
  import type { SortKey } from './dictionary/helpers';
  import DictionaryToolbar from './dictionary/DictionaryToolbar.svelte';
  import DictionaryList from './dictionary/DictionaryList.svelte';
  import DictionaryInspector from './dictionary/DictionaryInspector.svelte';
  import DictionaryModal from './dictionary/DictionaryModal.svelte';

  let search = $state('');
  let debouncedSearch = $state('');
  let sort = $state<SortKey>('newest');
  let selected = $state<DictionaryEntry | null>(null);
  let modal = $state<{ mode: 'add' | 'edit'; entry?: DictionaryEntry } | null>(null);
  let deleteTarget = $state<number | null>(null);
  let inspectorDir = $state<1 | -1>(1);
  let leavingIds = $state<Set<number>>(new Set());

  $effect(() => {
    const currentSearch = search;
    const timer = window.setTimeout(() => { debouncedSearch = currentSearch; }, 120);
    return () => window.clearTimeout(timer);
  });

  const sorted = $derived.by(() => {
    const list = [...appStore.dictionary];
    if (sort === 'newest')         list.sort((a, b) => b.created_at.localeCompare(a.created_at));
    if (sort === 'oldest')         list.sort((a, b) => a.created_at.localeCompare(b.created_at));
    if (sort === 'alpha')          list.sort((a, b) => a.term.localeCompare(b.term));
    if (sort === 'most_corrected') list.sort((a, b) => b.correction_count - a.correction_count);
    return list;
  });
  const filtered = $derived.by(() => {
    const q = debouncedSearch.trim().toLowerCase();
    return q
      ? sorted.filter(e =>
          e.term.toLowerCase().includes(q) ||
          (e.mistake ?? '').toLowerCase().includes(q)
        )
      : sorted;
  });
  const visibleFiltered = $derived(filtered.filter((entry) => !leavingIds.has(entry.id)));

  onMount(() => {
    let unlisten: (() => void) | undefined;
    fetchDictionary();
    listen('verenu:dictionary-updated', () => fetchDictionary())
      .then((cleanup) => { unlisten = cleanup; })
      .catch(() => {});
    return () => { unlisten?.(); };
  });

  function selectRow(e: DictionaryEntry) {
    if (selected?.id === e.id) {
      inspectorDir = -1;
      selected = null;
    } else {
      inspectorDir = 1;
      selected = e;
    }
    deleteTarget = null;
  }

  function openAdd() {
    modal = { mode: 'add' };
  }

  function openEdit(e: DictionaryEntry) {
    modal = { mode: 'edit', entry: e };
  }

  function closeModal() { modal = null; }

  function upsertDictionaryEntry(entry: DictionaryEntry) {
    cancelDictionaryFetch();
    const next = appStore.dictionary.filter((item) => item.id !== entry.id);
    appStore.dictionary = [entry, ...next];
  }

  function handleSaved(entry: DictionaryEntry) {
    upsertDictionaryEntry(entry);
    selected = entry;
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
            await invoke('remove_dictionary_entry', { id });
            cancelDictionaryFetch();
            appStore.dictionary = appStore.dictionary.filter((entry) => entry.id !== id);
          } catch (err) {
            console.error(err);
            await emit('verenu:error', formatIpcError(err, 'Could not delete this vocabulary term'));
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

  function goToSnippets() {
    closeModal();
    appStore.currentPage = 'snippets';
  }
</script>

<svelte:window onkeydown={handleKeydown} />

<div class="content-inner list-page">
  <PageHeader title="Dictionary" description="Names and terms Verenu should spell your way." titleClass="page-h" />
  {#if appStore.dictionaryFetchStatus === 'error' && appStore.dictionary.length > 0}
    <div class="page-notice"><Callout severity="error" action={{ label: 'Try again', onclick: () => { void fetchDictionary(); } }}>{appStore.dictionaryFetchError || 'Could not load your dictionary. Try again.'}</Callout></div>
  {/if}

  <DictionaryToolbar bind:search bind:sort count={appStore.dictionary.length} onAdd={openAdd} />

  {#if appStore.dictionaryFetchStatus === 'loading' && appStore.dictionary.length === 0}
    <p class="fetch-status" role="status" aria-live="polite">Loading your dictionary…</p>
  {:else if appStore.dictionaryFetchStatus === 'error' && appStore.dictionary.length === 0}
    <div class="ui-card" role="alert">
      <EmptyState icon="warning" title="Could not load your dictionary" description={appStore.dictionaryFetchError || 'Try again.'}>
        {#snippet actions()}<button type="button" class="btn-ghost btn-compact" onclick={() => fetchDictionary()}>Try again</button>{/snippet}
      </EmptyState>
    </div>
  {:else if appStore.dictionary.length === 0}
    <div class="ui-card"><EmptyState icon="book" title="No terms yet" description="Add a name, brand, or piece of jargon that keeps coming out wrong." /></div>
  {:else}
    <div class="list-layout">
      <DictionaryList {filtered} {visibleFiltered} {search} selectedId={selected?.id ?? null} onSelect={selectRow} onClearSearch={() => { search = ''; }} />
      <DictionaryInspector {selected} {inspectorDir} {deleteTarget} onEdit={openEdit} onDelete={confirmDelete} />
    </div>
  {/if}
</div>

{#if modal}
  <DictionaryModal mode={modal.mode} entry={modal.entry} onClose={closeModal} onSaved={handleSaved} onGoToSnippets={goToSnippets} />
{/if}

<style>
  .content-inner { width: min(100%, var(--page-max)); min-width: 0; margin-inline: auto; padding: var(--page-pad-y) var(--page-pad-x) 36px; }
</style>
