<script lang="ts">
  import { onMount } from 'svelte';
  import Callout from '../Callout.svelte';
  import CompactSelect from '../CompactSelect.svelte';
  import EmptyState from '../EmptyState.svelte';
  import BenchmarkCaseDialog from './BenchmarkCaseDialog.svelte';
  import { invoke } from '../../tauri';
  import { CATEGORIES, categoryLabel, type BenchmarkCandidate, type BenchmarkPage } from '../../cleanupBenchmark';

  const filters = [{ value: '', label: 'All dictations' }, { value: 'labelled', label: 'My cases' }, ...CATEGORIES];

  let filter = $state('');
  let page = $state<BenchmarkPage | null>(null);
  let failure = $state('');
  let open = $state<BenchmarkCandidate | null>(null);
  let request = 0;

  async function load(more = false) {
    const current = ++request;
    failure = '';
    try {
      const next = await invoke<BenchmarkPage>('list_benchmark_candidates', { filter, offset: more ? page?.items.length ?? 0 : 0 });
      if (current !== request) return;
      page = more && page ? { ...next, items: [...page.items, ...next.items] } : next;
    } catch (error) {
      if (current === request) failure = String(error).slice(0, 200);
    }
  }

  function choose(value: string) { filter = value; page = null; void load(); }
  onMount(() => { void load(); });
</script>

<div class="benchmark" data-setting-target="developer-benchmark">
  <p class="intro">Mark dictations that cleanup got wrong and write what they should have said. A third of your cases are held back, so a new prompt is also tested on ones it was never tuned for.</p>
  <div class="bar">
    <CompactSelect value={filter} options={filters} label="Show" onchange={choose} width={210} />
    {#if page}<span class="count">{page.labelled} {page.labelled === 1 ? 'case' : 'cases'}, {page.holdout} held back</span>{/if}
  </div>
  {#if failure}<Callout severity="error" title="Dictations could not be loaded" compact>{failure}</Callout>{/if}
  {#if page}
    <div class="ui-card list">
    {#each page.items as item (item.id)}
      <button type="button" class="row" onclick={() => (open = item)}>
        <span class="output">{item.output}</span>
        <span class="meta">
          {#if item.label}<b class={item.label.verdict}>{item.label.verdict === 'bad' ? 'Bad' : 'Good'}{item.label.split === 'holdout' ? ', held back' : ''}</b>{/if}
          {(item.label?.categories ?? item.suggested).map(categoryLabel).join(', ') || 'No type'}
        </span>
      </button>
    {:else}
      <EmptyState title={filter ? 'Nothing matches this filter' : 'No dictations to judge yet'} description={filter ? '' : 'Turn on Keep every dictation in Developer Settings to collect them here.'} />
    {/each}
    </div>
    {#if page.items.length < page.total}<button type="button" class="btn-ghost btn-compact more" onclick={() => void load(true)}>Show more</button>{/if}
  {/if}
</div>

{#if open}
  <BenchmarkCaseDialog candidate={open} onclose={() => (open = null)} onsaved={() => { open = null; void load(); }} />
{/if}

<style>
  .intro { color: var(--ink-mute); font-size: 13px; line-height: 1.5; margin: 0 0 16px; max-width: 68ch; text-wrap: pretty; }
  .bar { align-items: center; display: flex; flex-wrap: wrap; gap: 10px; justify-content: space-between; margin-bottom: 12px; }
  .count { color: var(--ink-mute); font-size: var(--fs-small); font-variant-numeric: tabular-nums; }
  .list { overflow: hidden; }
  .row { background: transparent; border: 0; color: inherit; cursor: pointer; display: grid; font: inherit; gap: 4px; padding: 11px var(--s-4); text-align: left; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); width: 100%; }
  .row + .row { border-top: 1px solid var(--line-soft); }
  .row:hover { background: var(--control-hover); }
  .row:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .output { color: var(--ink-strong); display: -webkit-box; font-size: 13px; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; line-height: 1.45; overflow: hidden; overflow-wrap: anywhere; }
  .meta { color: var(--ink-mute); font-size: var(--fs-small); }
  .meta b { color: var(--ink-soft); font-weight: 600; margin-right: 6px; }
  .meta b.bad { color: var(--danger); }
  .more { margin-top: 12px; }
</style>
