<script lang="ts">
  import { onMount } from 'svelte';
  import Callout from '../Callout.svelte';
  import CompactSelect from '../CompactSelect.svelte';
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
  <p class="intro">
    Mark dictations that cleanup got wrong and write what they should have said. The types are guesses from the wording, to help you find hard ones.
    About a third of your cases are held back, so prompt changes can be tested on dictations they were never tuned for.
  </p>
  <div class="bar">
    <CompactSelect value={filter} options={filters} label="Show" onchange={choose} width={210} />
    {#if page}<span class="count">{page.labelled} {page.labelled === 1 ? 'case' : 'cases'}, {page.holdout} held back</span>{/if}
  </div>
  {#if failure}<Callout severity="error" title="Dictations could not be loaded" compact>{failure}</Callout>{/if}
  {#if page}
    {#each page.items as item (item.id)}
      <button type="button" class="row" onclick={() => (open = item)}>
        <span class="output">{item.output}</span>
        <span class="meta">
          {#if item.label}<b class={item.label.verdict}>{item.label.verdict === 'bad' ? 'Bad' : 'Good'}{item.label.split === 'holdout' ? ', held back' : ''}</b>{/if}
          {(item.label?.categories ?? item.suggested).map(categoryLabel).join(', ') || 'No type'}
        </span>
      </button>
    {:else}
      <p class="dx-empty">{filter ? 'Nothing matches this filter.' : 'Turn on Keep every dictation in Developer Settings to collect dictations here.'}</p>
    {/each}
    {#if page.items.length < page.total}<button type="button" class="btn-ghost btn-compact more" onclick={() => void load(true)}>Show more</button>{/if}
  {/if}
</div>

{#if open}
  <BenchmarkCaseDialog candidate={open} onclose={() => (open = null)} onsaved={() => { open = null; void load(); }} />
{/if}

<style>
  .intro { margin:0 0 16px; font-size:12.5px; line-height:1.5; color:var(--ink-mute); max-width:68ch; }
  .bar { display:flex; flex-wrap:wrap; align-items:center; justify-content:space-between; gap:10px; margin-bottom:12px; }
  .count { font-size:12px; color:var(--ink-mute); }
  .row { all:unset; box-sizing:border-box; display:grid; gap:4px; width:100%; padding:11px 6px; border-bottom:1px solid var(--line-soft); border-radius:var(--r-sm); cursor:pointer; transition:background var(--ui-duration-fast, 150ms) ease; }
  .row:hover { background:var(--control-hover); }
  .row:focus-visible { outline:2px solid var(--ink-strong); outline-offset:-2px; }
  .output { font-size:13px; line-height:1.45; color:var(--ink); display:-webkit-box; -webkit-line-clamp:2; line-clamp:2; -webkit-box-orient:vertical; overflow:hidden; overflow-wrap:anywhere; }
  .meta { font-size:11.5px; color:var(--ink-mute); }
  .meta b { margin-right:6px; font-weight:500; color:var(--ink-soft); }
  .meta b.bad { color:var(--danger); }
  .more { margin-top:12px; }
</style>
