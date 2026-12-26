<script lang="ts">
  import EmptyState from '../../components/EmptyState.svelte';
  import { fmtPercent } from './analytics';
  import ChartFrame from './ChartFrame.svelte';
  import { fmtNumber } from './helpers';
  import { barPath, fmtWait } from './story';
  import type { InsightsPayload } from './types';

  let { data }: { data: InsightsPayload } = $props();

  const HEIGHT = 120;
  const BUCKET_S = 0.5;
  let active = $state<number | null>(null);

  const speed = $derived(data.speed);
  const waits = $derived(speed.waits);
  const lastBucket = $derived(waits.length - 1);
  const max = $derived(Math.max(1, ...waits));
  const middle = $derived(Math.min(lastBucket, Math.floor(speed.median_ms / 1000 / BUCKET_S)));
  const slowest = $derived(Math.max(1, ...speed.models.map((model) => model.p90_ms)));
  const tall = (i: number) => (waits[i] > 0 ? Math.max(3, (waits[i] / max) * (HEIGHT - 4)) : 0);
  const span = (i: number) => (i === lastBucket ? `${i * BUCKET_S} s or more` : `${(i * BUCKET_S).toFixed(1)} to ${((i + 1) * BUCKET_S).toFixed(1)} s`);
  const dictations = (n: number) => `${fmtNumber(n)} ${n === 1 ? 'dictation' : 'dictations'}`;

  // A dictation can hit more than one of these, so they are listed and never summed.
  const problems = $derived([
    { label: 'Used a backup model', count: speed.fallbacks },
    { label: 'Pasted without clean-up', count: speed.cleanup_failures },
    { label: 'Could not insert the text', count: speed.insert_failures },
  ]);
  const TASKS: Record<string, string> = { transcription: 'Speech to text', cleanup: 'Clean-up' };
</script>

{#if speed.measured === 0}
  <div class="ui-card"><EmptyState icon="gauge" title="No timings in this period" description="Verenu times each dictation and keeps the result with your history. Newer dictations will show up here." /></div>
{:else}
  <section class="ui-card pad" aria-labelledby="wait-h">
    <h2 class="ui-group-title" id="wait-h">{speed.measured === 1 ? `Your text took ${fmtWait(speed.median_ms)}` : `Your text usually takes ${fmtWait(speed.median_ms)}`}</h2>
    <p class="ui-group-desc">From letting go of the shortcut to the text landing. {#if speed.measured >= 10}Nine in ten took under {fmtWait(speed.p90_ms)}.{/if}</p>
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
    {#if speed.measured > 1}<p class="key" aria-hidden="true"><i></i>Half of your dictations are done by here</p>{/if}
  </section>

  {#if speed.models.length > 0}
    <section class="ui-card pad" aria-labelledby="models-h">
      <h2 class="ui-group-title" id="models-h">Where the time goes</h2>
      <p class="ui-group-desc">How long each model takes to answer.</p>
      <table class="rank-table">
        <thead><tr><th scope="col">Model</th><th scope="col" class="num">Usually</th><th scope="col" class="num">Nine in ten</th><th scope="col" class="num wide-only">Dictations</th></tr></thead>
        <tbody>
          {#each speed.models as model (`${model.task}:${model.provider}:${model.model}`)}
            <tr>
              <th scope="row">
                <span class="model" title={model.model}>{model.model}</span>
                <small>{TASKS[model.task] ?? model.task}</small>
                <span class="rank-track range" aria-hidden="true">
                  <span style:width="{(model.p90_ms / slowest) * 100}%"></span>
                  <span class="strong" style:width="{(model.median_ms / slowest) * 100}%"></span>
                </span>
              </th>
              <td class="num strong">{fmtWait(model.median_ms)}</td>
              <td class="num">{fmtWait(model.p90_ms)}</td>
              <td class="num wide-only">{fmtNumber(model.dictations)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
      <p class="key" aria-hidden="true"><i></i>Usual wait<i class="rest"></i>Nine in ten waits</p>
    </section>
  {/if}

  <section class="ui-card pad" aria-labelledby="smooth-h">
    <h2 class="ui-group-title" id="smooth-h">{speed.smooth === speed.measured ? (speed.measured === 1 ? 'It went through without a hitch' : `All ${fmtNumber(speed.measured)} went through without a hitch`) : `${fmtPercent(speed.smooth / speed.measured)} went through without a hitch`}</h2>
    <p class="ui-group-desc">Out of {dictations(speed.measured)} with a saved log. A dictation that produced no text leaves none, so it is not counted.</p>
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
  .key { display: flex; align-items: center; gap: 6px; margin: var(--s-2) 0 0; color: var(--ink-mute); font-size: var(--fs-caption); }
  .key i { width: 8px; height: 8px; border-radius: 2px; background: var(--voice); }
  .key i.rest { margin-left: 10px; background: var(--line-strong); }
  .model { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  th small { display: block; color: var(--ink-mute); font-size: var(--fs-small); font-weight: 400; }
</style>
