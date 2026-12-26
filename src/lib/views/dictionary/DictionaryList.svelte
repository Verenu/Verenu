<script lang="ts">
  import { flip } from 'svelte/animate';
  import { expoOut } from 'svelte/easing';
  import type { DictionaryEntry } from '../../stores';
  import { listItemCollapse, MOTION_MS, motionMs } from '../../motion';
  import EmptyState from '../../components/EmptyState.svelte';
  import { fmtDate } from './helpers';

  let { filtered, visibleFiltered, search, selectedId, onSelect, onClearSearch }: {
    filtered: DictionaryEntry[];
    visibleFiltered: DictionaryEntry[];
    search: string;
    selectedId: number | null;
    onSelect: (e: DictionaryEntry) => void;
    onClearSearch: () => void;
  } = $props();
</script>

<div class="list-col dict-list-col">
  <div class="ui-card list-card">
    {#if filtered.length === 0}
      <EmptyState title="No matching terms" description={`Nothing matches "${search}".`}>
        {#snippet actions()}<button type="button" class="btn-ghost btn-compact" onclick={onClearSearch}>Clear search</button>{/snippet}
      </EmptyState>
    {:else}
      {#each visibleFiltered as e (e.id)}
        <button type="button" class="list-row dict-row" class:is-selected={selectedId === e.id} aria-pressed={selectedId === e.id}
          animate:flip={{ duration: motionMs(MOTION_MS.panel), easing: expoOut }} out:listItemCollapse={{ duration: 200 }} onclick={() => onSelect(e)}>
          <span class="list-row-main">
            <span class="list-row-title" dir="auto">{e.term}</span>
            {#if e.auto_learned}<span class="ui-badge dict-auto-star" title="Verenu added this after you corrected it">Learned</span>{/if}
            {#if e.mistake}<span class="list-row-detail"><span class="dict-often-label">often:</span> "{e.mistake}"</span>{/if}
          </span>
          <span class="list-row-meta">
            {#if e.correction_count > 0}<span>Fixed {e.correction_count === 1 ? 'once' : `${e.correction_count} times`}</span>{/if}
            <span>{fmtDate(e.created_at)}</span>
          </span>
        </button>
      {/each}
    {/if}
  </div>
</div>
