<script lang="ts">
  import EmptyState from '../../components/EmptyState.svelte';
  import { modelDisplayLabel } from '../../components/settings/models';
  import type { ProviderId } from '../../settings';
  import { costPerThousandWords, fmtPercent } from './analytics';
  import { fmtDuration, fmtNumber } from './helpers';
  import { isLocalModel, money } from './overview';
  import { estimateCost, type PricingSnapshot } from './pricing';
  import type { InsightsPayload, InsightsProviderUsage } from './types';

  let { data, pricing }: { data: InsightsPayload; pricing: PricingSnapshot | null } = $props();

  const summary = $derived(estimateCost(data.providers, pricing));
  // A model on this device costs nothing, which is a known price.
  const priced = $derived(summary.rows.some((row) => row.cost !== null || isLocalModel(row)));
  const perThousand = $derived(costPerThousandWords(priced ? summary.total : null, data.totals.words_in_range));
  /** A month like this one. A week or less is too little to stretch that far. */
  const perMonth = $derived(priced && data.daily.length >= 14 ? (summary.total / data.daily.length) * 30 : null);
  const most = $derived(Math.max(...summary.rows.map((row) => row.share), 0.0001));

  function used(row: InsightsProviderUsage): string {
    if (row.task === 'transcription') return `${fmtDuration(row.audio_ms)} of speech`;
    return `about ${fmtNumber((row.input_chars + row.output_chars) / 4)} tokens`;
  }
</script>

{#if summary.rows.length === 0}
  <div><EmptyState icon="coins" title="No model use in this period" description="Costs show up here once a cloud model transcribes or cleans up a dictation." /></div>
{:else}
  <section class="block" aria-labelledby="cost-h">
    <h2 class="sr" id="cost-h">Estimated cost</h2>
    <dl class="figure-row big">
      <div><dt>{data.range_days > 0 ? `Last ${data.range_days} days` : 'All time'}</dt><dd class="ui-num">{priced ? money(summary.total) : 'Unknown'}</dd></div>
      <div><dt>Per 1,000 words</dt><dd class="ui-num">{perThousand === null ? '–' : money(perThousand)}</dd></div>
      {#if perMonth !== null && data.range_days !== 30}<div><dt>A month at this pace</dt><dd class="ui-num">{money(perMonth)}</dd></div>{/if}
      <div><dt>Per dictation</dt><dd class="ui-num">{priced && data.totals.total_transcriptions > 0 ? money(summary.total / data.totals.total_transcriptions) : '–'}</dd></div>
    </dl>
  </section>

  <section class="block" aria-labelledby="cost-models-h">
    <h2 id="cost-models-h">By model</h2>
    <table class="rank-table">
      <tbody>
        {#each summary.rows as row, i (`${row.provider}:${row.model}:${row.task}`)}
          <tr>
            <th scope="row">
              <span class="model" title="{row.model}, {used(row)}">{modelDisplayLabel(row.provider as ProviderId, row.model)}</span>
              <small>{row.task === 'transcription' ? 'Speech to text' : 'Cleanup'}</small>
              {#if row.share > 0}<span class="rank-track" aria-hidden="true"><span class:strong={i === 0} style:width="{(Math.max(0.006, row.share / most)) * 100}%"></span></span>{/if}
            </th>
            <td class="num strong">{isLocalModel(row) ? 'Free' : row.cost === null ? 'No price' : money(row.cost)}</td>
          </tr>
        {/each}
      </tbody>
    </table>
    <p class="note">An estimate from list prices. Your providers bill you, not Verenu.{#if summary.rows.some((row) => row.cost === null && !isLocalModel(row))}{' '}Models with no known price are left out.{/if}</p>
  </section>
{/if}

<style>
  .model { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  th small { display: block; color: var(--ink-mute); font-size: var(--fs-small); font-weight: 400; }
  .note { margin: var(--s-3) 0 0; color: var(--ink-mute); font-size: var(--fs-small); }
</style>
