<script lang="ts">
  import { flip } from 'svelte/animate';
  import { expoOut } from 'svelte/easing';
  import type { Snippet } from '../../stores';
  import { listItemCollapse, MOTION_MS, motionMs } from '../../motion';
  import EmptyState from '../../components/EmptyState.svelte';
  import { fmtDate } from './helpers';

  let { filtered, visibleFiltered, search, selectedId, onSelect, onClearSearch }: {
    filtered: Snippet[];
    visibleFiltered: Snippet[];
    search: string;
    selectedId: number | null;
    onSelect: (s: Snippet) => void;
    onClearSearch: () => void;
  } = $props();
</script>

<div class="list-col snip-list-col">
  <div class="ui-card list-card">
    {#if filtered.length === 0}
      <EmptyState title="No matching snippets" description={`Nothing matches "${search}".`}>
        {#snippet actions()}<button type="button" class="btn-ghost btn-compact" onclick={onClearSearch}>Clear search</button>{/snippet}
      </EmptyState>
    {:else}
      {#each visibleFiltered as s (s.id)}
        <button type="button" class="list-row snip-row" class:is-selected={selectedId === s.id} aria-pressed={selectedId === s.id}
          animate:flip={{ duration: motionMs(MOTION_MS.panel), easing: expoOut }} out:listItemCollapse={{ duration: 200 }} onclick={() => onSelect(s)}>
          <span class="list-row-main snip-main">
            <span class="list-row-title" dir="auto">{s.trigger}</span>
            <span class="list-row-detail" dir="auto">{s.expansion}</span>
          </span>
          <span class="list-row-meta">
            <span>{s.use_count === 0 ? 'Not used yet' : s.use_count === 1 ? 'Used once' : `Used ${s.use_count} times`}</span>
            <span>{fmtDate(s.created_at)}</span>
          </span>
        </button>
      {/each}
    {/if}
  </div>
</div>

<style>
  .snip-main { flex-direction: column; flex-wrap: nowrap; align-items: flex-start; }
</style>
