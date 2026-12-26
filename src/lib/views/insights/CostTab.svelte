<script lang="ts">
  import EmptyState from '../../components/EmptyState.svelte';
  import { costPerThousandWords, fmtPercent } from './analytics';
  import { fmtDuration, fmtNumber, fmtUsd } from './helpers';
  import { estimateCost, type PricingSnapshot } from './pricing';
  import type { InsightsPayload, InsightsProviderUsage } from './types';

  let { data, pricing }: { data: InsightsPayload; pricing: PricingSnapshot | null } = $props();

  const isLocal = (row: InsightsProviderUsage) => row.provider === 'local' || row.provider === 'apple-intelligence';
  const summary = $derived(estimateCost(data.providers, pricing));
  // A model on this device costs nothing, which is a known price.
  const priced = $derived(summary.rows.some((row) => row.cost !== null || isLocal(row)));
  const perThousand = $derived(costPerThousandWords(priced ? summary.total : null, data.totals.words_in_range));
  /** A month like this one. A week or less is too little to stretch that far. */
  const perMonth = $derived(priced && data.daily.length >= 14 ? (summary.total / data.daily.length) * 30 : null);
  const most = $derived(Math.max(...summary.rows.map((row) => row.share), 0.0001));

  /** Dollars from a dollar up, cents with two useful digits below that. */
  function money(n: number): string {
    if (n <= 0 || n >= 1) return fmtUsd(n);
    const cents = Number((n * 100).toPrecision(2));
    return cents < 0.01 ? 'Under 0.01¢' : `${cents}¢`;
  }

  function used(row: InsightsProviderUsage): string {
    if (row.task === 'transcription') return `${fmtDuration(row.audio_ms)} of speech`;
    return `about ${fmtNumber((row.input_chars + row.output_chars) / 4)} tokens`;
  }
</script>

{#if summary.rows.length === 0}
  <div class="ui-card"><EmptyState icon="coins" title="No model use in this period" description="Costs show up here once a cloud model transcribes or cleans up a dictation." /></div>
{:else}
  <section class="ui-card pad" aria-labelledby="cost-h">
    <h2 class="ui-group-title" id="cost-h">Estimated cost</h2>
    <p class="ui-group-desc">Billed by your providers, not by Verenu. Worked out from your usage and list prices, so free tiers and discounts are not included.</p>
    <dl class="figure-row big">
      <div><dt>{data.range_days > 0 ? `Last ${data.range_days} days` : 'All time'}</dt><dd class="ui-num">{priced ? money(summary.total) : 'Unknown'}</dd></div>
      <div><dt>Per 1,000 words</dt><dd class="ui-num">{perThousand === null ? '–' : money(perThousand)}</dd></div>
      {#if perMonth !== null && data.range_days !== 30}<div><dt>A month at this pace</dt><dd class="ui-num">{money(perMonth)}</dd></div>{/if}
      <div><dt>Per dictation</dt><dd class="ui-num">{priced && data.totals.total_transcriptions > 0 ? money(summary.total / data.totals.total_transcriptions) : '–'}</dd></div>
    </dl>
  </section>

  <section class="ui-card pad" aria-labelledby="cost-models-h">
    <h2 class="ui-group-title" id="cost-models-h">By model</h2>
    <table class="rank-table">
      <thead><tr><th scope="col">Model</th><th scope="col" class="num wide-only">Calls</th><th scope="col" class="num">Share</th><th scope="col" class="num">Cost</th></tr></thead>
      <tbody>
        {#each summary.rows as row, i (`${row.provider}:${row.model}:${row.task}`)}
          <tr>
            <th scope="row">
              <span class="model" title={row.model}>{row.model}</span>
              <small>{row.task === 'transcription' ? 'Speech to text' : 'Clean-up'}, {used(row)}</small>
              {#if row.share > 0}<span class="rank-track" aria-hidden="true"><span class:strong={i === 0} style:width="{(Math.max(0.006, row.share / most)) * 100}%"></span></span>{/if}
            </th>
            <td class="num wide-only">{fmtNumber(row.calls)}</td>
            <td class="num">{row.cost === null || row.share === 0 ? '' : fmtPercent(row.share)}</td>
            <td class="num strong">{isLocal(row) ? 'Free' : row.cost === null ? 'No price' : money(row.cost)}</td>
          </tr>
        {/each}
      </tbody>
    </table>
    {#if summary.rows.some((row) => row.cost === null && !isLocal(row))}<p class="note">Models without a known price are not in the total.</p>{/if}
  </section>
{/if}

<style>
  .model { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  th small { display: block; color: var(--ink-mute); font-size: var(--fs-small); font-weight: 400; }
  .note { margin: var(--s-3) 0 0; color: var(--ink-mute); font-size: var(--fs-small); }
</style>
