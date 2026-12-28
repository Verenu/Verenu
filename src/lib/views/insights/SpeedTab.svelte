<script lang="ts">
  import Disclosure from '../../components/Disclosure.svelte';
  import EmptyState from '../../components/EmptyState.svelte';
  import { modelDisplayLabel } from '../../components/settings/models';
  import type { ProviderId } from '../../settings';
  import { costPerThousandWords, fmtPercent } from './analytics';
  import { phone } from '../../phone/phone.svelte';
  import ChartFrame from './ChartFrame.svelte';
  import { growing } from './chartMotion.svelte';
  import { fmtDuration, fmtNumber } from './helpers';
  import { hasUnknownPrice, hasWaits, isLocalModel, modelRows, money } from './overview';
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
  const bars = growing(() => waits.map((_, i) => tall(i)));
  const span = (i: number) => (i === lastBucket ? `${i * BUCKET_S} s or more` : `${(i * BUCKET_S).toFixed(1)} to ${((i + 1) * BUCKET_S).toFixed(1)} s`);
  const dictations = (n: number) => `${fmtNumber(n)} ${n === 1 ? 'dictation' : 'dictations'}`;

  const cost = $derived(estimateCost(data.providers, pricing));
  const priced = $derived(cost.rows.some((row) => row.cost !== null || isLocalModel(row)));
  const perThousand = $derived(costPerThousandWords(priced ? cost.total : null, data.totals.words_in_range));
  const unpriced = $derived(hasUnknownPrice(cost.rows));
  const models = $derived(modelRows(speed.models, cost.rows));

  const ofAll = (count: number) => count > 0 ? `${fmtNumber(count)} of ${fmtNumber(speed.measured)}` : 'None';
  const perCost = $derived([
    ...(priced && cost.total > 0 && perThousand !== null ? [{ label: 'Cost per 1,000 words', value: money(perThousand) }] : []),
    ...(priced && cost.total > 0 && data.totals.total_transcriptions > 0 ? [{ label: 'Cost per dictation', value: money(cost.total / data.totals.total_transcriptions) }] : []),
  ]);
  // A dictation can hit more than one of the last three, so they are listed and never summed.
  const facts = $derived([
    ...(phone.on ? perCost : []),
    ...(speed.measured > 0 ? [
      { label: 'Used a backup model', value: ofAll(speed.fallbacks) },
      { label: 'Pasted without cleanup', value: ofAll(speed.cleanup_failures) },
      { label: 'Could not insert the text', value: ofAll(speed.insert_failures) },
    ] : []),
  ]);

  function used(row: InsightsProviderUsage): string {
    if (row.task === 'transcription') return `${fmtDuration(row.audio_ms)} of speech`;
    return `about ${fmtNumber((row.input_chars + row.output_chars) / 4)} tokens`;
  }
</script>

{#if speed.measured === 0 && models.length === 0}
  <div><EmptyState icon="gauge" title="No timings in this period" /></div>
{/if}

<div class:pair={!phone.on}>
{#if hasWaits(data)}
  <section class="block" aria-labelledby="wait-h">
    <h2 id="wait-h">{speed.measured === 1 ? `Your text took ${fmtWait(speed.median_ms)}` : `Your text usually takes ${fmtWait(speed.median_ms)}`}</h2>
    <div class="chart">
      <ChartFrame
        count={waits.length}
        height={HEIGHT}
        small={!phone.on}
        start={middle}
        label="Dictations by how long the text took."
        valueText={(i) => `${span(i)}: ${dictations(waits[i])}`}
        tooltipY={(i) => HEIGHT - tall(i)}
        bind:active
      >
        {#snippet children({ width, band, x, active })}
          {@const bar = Math.min(phone.on ? 48 : 24, band - 2)}
          {#each bars.current as height, i (i)}
            {#if height > 0}<path class="wait" class:middle={i === middle} class:on={active === i} d={barPath(x(i) - bar / 2, HEIGHT - height, bar, height)} />{/if}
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
    <h2 id="cost-h">{cost.total > 0 ? `It cost about ${money(cost.total)}` : unpriced ? `No known price for ${priced ? 'some' : 'these'} models` : 'It cost nothing'}</h2>
    {#if !phone.on && perCost.length > 0}
      <dl class="figure-row">{#each perCost as fact (fact.label)}<div><dt>{fact.label}</dt><dd class="ui-num">{fact.value}</dd></div>{/each}</dl>
    {/if}
  </section>
{/if}
</div>

{#if models.length > 0 || speed.measured > 0}
  <Disclosure label="Details" id="speed-details" class="details">
    {#if models.length > 0}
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
    {/if}
    <table class="rank-table">
      <tbody>
        {#each facts as fact (fact.label)}<tr><th scope="row">{fact.label}</th><td class="num">{fact.value}</td></tr>{/each}
      </tbody>
    </table>
    {#if priced && cost.total > 0}<p class="note">Costs are estimates from list prices. Your providers bill you, not Verenu.{#if unpriced}{' '}Models with no known price are left out.{/if}</p>{/if}
  </Disclosure>
{/if}

<style>
  .chart { margin-top: var(--s-5); }
  .wait { fill: var(--voice); opacity: 0.4; transition: opacity 160ms var(--ui-ease-out); }
  .wait.middle { opacity: 1; }
  .wait.on { opacity: 0.8; }
  .wait.on.middle { opacity: 1; }
  line { stroke: var(--line-strong); shape-rendering: crispEdges; }
  .model { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  th small { display: block; color: var(--ink-mute); font-size: var(--fs-small); font-weight: 400; }
  .rank-table .num { min-width: 64px; }
  thead th { padding-block: 0 var(--s-2); color: var(--ink-mute); font-size: var(--fs-small); }
  :global(.details) { margin-top: var(--s-6); }
  :global(#speed-details) { padding-top: var(--s-4); }
  .rank-table + .rank-table { margin-top: var(--s-6); }
</style>
