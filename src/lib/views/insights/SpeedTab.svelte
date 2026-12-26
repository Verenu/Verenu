<script lang="ts">
  import EmptyState from '../../components/EmptyState.svelte';
  import { modelDisplayLabel } from '../../components/settings/models';
  import type { ProviderId } from '../../settings';
  import { costPerThousandWords, fmtPercent } from './analytics';
  import ChartFrame from './ChartFrame.svelte';
  import { fmtDuration, fmtNumber } from './helpers';
  import { isLocalModel, modelRows, money } from './overview';
  import { estimateCost, type PricingSnapshot } from './pricing';
  import { barPath, fmtWait } from './story';
  import type { InsightsPayload, InsightsProviderUsage } from './types';

  let { data, pricing }: { data: InsightsPayload; pricing: PricingSnapshot | null } = $props();

  const HEIGHT = 120;
  const BUCKET_S = 0.5;
  let active = $state<number | null>(null);

  const speed = $derived(data.speed);
  const waits = $derived(speed.waits);
  const lastBucket = $derived(waits.length - 1);
  const max = $derived(Math.max(1, ...waits));
  const middle = $derived(Math.min(lastBucket, Math.floor(speed.median_ms / 1000 / BUCKET_S)));
  const tall = (i: number) => (waits[i] > 0 ? Math.max(3, (waits[i] / max) * (HEIGHT - 4)) : 0);
  const span = (i: number) => (i === lastBucket ? `${i * BUCKET_S} s or more` : `${(i * BUCKET_S).toFixed(1)} to ${((i + 1) * BUCKET_S).toFixed(1)} s`);
  const dictations = (n: number) => `${fmtNumber(n)} ${n === 1 ? 'dictation' : 'dictations'}`;

  // A dictation can hit more than one of these, so they are listed and never summed.
  const problems = $derived([
    { label: 'Used a backup model', count: speed.fallbacks },
    { label: 'Pasted without cleanup', count: speed.cleanup_failures },
    { label: 'Could not insert the text', count: speed.insert_failures },
  ]);

  const cost = $derived(estimateCost(data.providers, pricing));
  // A model on this device costs nothing, which is a known price.
  const priced = $derived(cost.rows.some((row) => row.cost !== null || isLocalModel(row)));
  const perThousand = $derived(costPerThousandWords(priced ? cost.total : null, data.totals.words_in_range));
  const unpriced = $derived(cost.rows.some((row) => row.cost === null && !isLocalModel(row)));
  const models = $derived(modelRows(speed.models, cost.rows));

  function used(row: InsightsProviderUsage): string {
    if (row.task === 'transcription') return `${fmtDuration(row.audio_ms)} of speech`;
    return `about ${fmtNumber((row.input_chars + row.output_chars) / 4)} tokens`;
  }
</script>

{#if speed.measured === 0 && models.length === 0}
  <div><EmptyState icon="gauge" title="No timings in this period" /></div>
{/if}

{#if speed.measured > 0}
  <section class="block" aria-labelledby="wait-h">
    <h2 id="wait-h">{speed.measured === 1 ? `Your text took ${fmtWait(speed.median_ms)}` : `Your text usually takes ${fmtWait(speed.median_ms)}`}</h2>
    <div class="chart">
      <ChartFrame
        count={waits.length}
        height={HEIGHT}
        start={middle}
        label="Dictations by how long the text took."
        valueText={(i) => `${span(i)}: ${dictations(waits[i])}`}
        tooltipY={(i) => HEIGHT - tall(i)}
        bind:active
      >
        {#snippet children({ width, band, x, active })}
          {#each waits as count, i (i)}
            {#if count > 0}<path class="wait" class:middle={i === middle} class:on={active === i} d={barPath(x(i) - Math.min(48, band - 2) / 2, HEIGHT - tall(i), Math.min(48, band - 2), tall(i))} />{/if}
          {/each}
          <line x1="0" x2={width} y1={HEIGHT} y2={HEIGHT} />
        {/snippet}
        {#snippet axis({ x })}
          {#each waits as _, i (i)}{#if i % 2 === 0}<span style:transform="translateX({x(i) - (x(1) - x(0)) / 2}px) translateX({i === 0 ? 0 : -50}%)">{i === lastBucket ? `${i * BUCKET_S} s+` : `${i * BUCKET_S} s`}</span>{/if}{/each}
        {/snippet}
        {#snippet tooltip(i)}
          <strong>{dictations(waits[i])}</strong>
          <div>{fmtPercent(waits[i] / speed.measured)}, {span(i)}</div>
        {/snippet}
      </ChartFrame>
    </div>
  </section>
{/if}

{#if cost.rows.length > 0}
  <section class="block" aria-labelledby="cost-h">
    <h2 id="cost-h">{!priced ? 'No known price for these models' : cost.total > 0 ? `It cost about ${money(cost.total)}` : 'It cost nothing'}</h2>
    {#if priced && cost.total > 0}
      <dl class="figure-row">
        {#if perThousand !== null}<div><dt>Per 1,000 words</dt><dd class="ui-num">{money(perThousand)}</dd></div>{/if}
        {#if data.totals.total_transcriptions > 0}<div><dt>Per dictation</dt><dd class="ui-num">{money(cost.total / data.totals.total_transcriptions)}</dd></div>{/if}
      </dl>
      <p class="note">An estimate from list prices. Your providers bill you, not Verenu.{#if unpriced}{' '}Models with no known price are left out.{/if}</p>
    {/if}
  </section>
{/if}

{#if models.length > 0}
  <section class="block" aria-labelledby="models-h">
    <h2 class="sr" id="models-h">By model</h2>
    <table class="rank-table">
      <thead><tr><th scope="col">Model</th><th scope="col" class="num">Time</th><th scope="col" class="num">Cost</th></tr></thead>
      <tbody>
        {#each models as row (row.key)}
          <tr>
            <th scope="row">
              <span class="model" title={row.usage ? `${row.model}, ${used(row.usage)}` : row.model}>{modelDisplayLabel(row.provider as ProviderId, row.model)}</span>
              <small>{row.task === 'transcription' ? 'Speech to text' : 'Cleanup'}</small>
            </th>
            <td class="num">{row.median_ms === null ? '–' : fmtWait(row.median_ms)}</td>
            <td class="num">{isLocalModel(row) ? 'Free' : !row.usage || row.usage.cost === null ? 'No price' : money(row.usage.cost)}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </section>
{/if}

{#if speed.measured > 0}
  <section class="block" aria-labelledby="smooth-h">
    <h2 id="smooth-h">{speed.smooth === speed.measured ? (speed.measured === 1 ? 'It went through without a hitch' : `All ${fmtNumber(speed.measured)} went through without a hitch`) : `${fmtPercent(speed.smooth / speed.measured)} went through without a hitch`}</h2>
    <dl class="figure-row">
      {#each problems as problem (problem.label)}
        <div><dt>{problem.label}</dt><dd class="ui-num">{fmtNumber(problem.count)}{#if problem.count > 0}<small>{fmtPercent(problem.count / speed.measured)}</small>{/if}</dd></div>
      {/each}
    </dl>
  </section>
{/if}

<style>
  .chart { margin-top: var(--s-5); }
  .wait { fill: var(--ink-faint); opacity: 0.6; }
  .wait.middle { fill: var(--voice); opacity: 1; }
  .wait.on { opacity: 1; }
  .wait.on:not(.middle) { fill: var(--ink-soft); }
  line { stroke: var(--line-strong); shape-rendering: crispEdges; }
  .model { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  th small { display: block; color: var(--ink-mute); font-size: var(--fs-small); font-weight: 400; }
  .rank-table .num { min-width: 64px; }
  thead th { padding-block: 0 var(--s-2); color: var(--ink-mute); font-size: var(--fs-small); }
</style>
