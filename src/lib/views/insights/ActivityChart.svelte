<script lang="ts">
  import ChartFrame from './ChartFrame.svelte';
  import { growing } from './chartMotion.svelte';
  import { activityDescription, activityLabel, activityRangeDescription, alignActivity, type GithubSnapshot } from './github';
  import { fmtCompact, fmtDay, fmtDayLong, fmtNumber, niceCeiling, parseLocalDay } from './helpers';
  import { typing } from './session.svelte';
  import { barPath, bucketDays, chartUnit, fmtSpokenDuration, labelIndexes, metricValue, niceBand, type ActivityBucket, type ChartMetric } from './story';
  import type { InsightsDay } from './types';

  let {
    daily,
    metric,
    kept = 1,
    github = null,
    rangeText,
    plain = false,
    onactive,
  }: {
    daily: InsightsDay[];
    metric: ChartMetric;
    /** Share of the spoken words that made it into the text, for time saved. */
    kept?: number;
    github?: GithubSnapshot | null;
    /** "the last 30 days" */
    rangeText: string;
    /** Bars across the whole width with only the top value named, for a phone. */
    plain?: boolean;
    onactive?: (index: number | null) => void;
  } = $props();

  const HEIGHT = $derived(plain ? 210 : 232);
  /** Room for the label over the tallest bar, below the figures above the chart. */
  const TOP = $derived(plain ? 4 : 36);
  const STRIP = 34;
  const TITLES: Record<ChartMetric, string> = { words: 'Words per', saved: 'Time saved per', pace: 'Pace per' };

  let active = $state<number | null>(null);
  $effect(() => { onactive?.(active); });

  const unit = $derived(chartUnit(daily.length));
  const activity = $derived(alignActivity(daily, github));
  const buckets = $derived(bucketDays(daily, unit, activity));
  const valuesOf = (figure: ChartMetric) => buckets.map((bucket) => metricValue(bucket, figure, typing.wpm, kept));
  const isKnown = (value: number | null): value is number => value !== null;
  const scaleOf = (figure: ChartMetric, measured: number[]) =>
    figure === 'pace' ? niceBand(measured) : { min: 0, max: plain ? Math.max(1, ...measured) : niceCeiling(Math.max(0, ...measured)) };
  const values = $derived(valuesOf(metric));
  const known = $derived(values.filter(isKnown));
  const scale = $derived(scaleOf(metric, known));
  const y = (value: number) => TOP + (HEIGHT - TOP) * (1 - (value - scale.min) / (scale.max - scale.min));
  const bars = growing(() => values.map((value) => metric === 'pace' || !((value ?? 0) > 0) ? 0 : Math.max(2, HEIGHT - y(value ?? 0))));
  const ticksOf = ({ min, max }: { min: number; max: number }) => [max, (max + min) / 2, ...(min > 0 ? [min] : [])];
  const ticks = $derived(ticksOf(scale));

  /** Mean of what the bars show. Pace is weighted by time, so short days do not skew it. */
  const mean = $derived.by(() => {
    if (metric !== 'pace') return known.length ? known.reduce((sum, value) => sum + value, 0) / known.length : 0;
    const measured = daily.filter((day) => day.words > 0 && day.speaking_ms > 0);
    const ms = measured.reduce((sum, day) => sum + day.speaking_ms, 0);
    return ms > 0 ? measured.reduce((sum, day) => sum + day.words, 0) / (ms / 60_000) : 0;
  });
  /** The day, week, or month with the most stands out, as in the smaller charts. */
  const top = $derived(Math.max(0, ...known));
  const showMean = $derived(known.filter((value) => value > 0).length >= 3 && mean > 0);

  function axisText(value: number, figure = metric, max = scale.max): string {
    if (figure === 'saved') {
      if (max >= 120) return `${Number((value / 60).toFixed(1))} h`;
      return `${Number(value.toFixed(1))} min`;
    }
    if (value < 10_000) return fmtNumber(value);
    const { value: short, suffix } = fmtCompact(value);
    return `${short.replace(/\.0$/, '')}${suffix}`;
  }
  // Wide enough for the labels of all three figures, so the bars stay put when the figure changes.
  const gutter = $derived(plain ? 0 : Math.max(52, ...(['words', 'saved', 'pace'] as const).flatMap((figure) => {
    const its = scaleOf(figure, valuesOf(figure).filter(isKnown));
    return ticksOf(its).map((tick) => axisText(tick, figure, its.max).length * 6.6 + 12);
  })));

  function valueLabel(value: number | null): string {
    if (metric === 'pace') return value === null ? 'No speech measured' : `${fmtNumber(value)} words a minute`;
    if (metric === 'saved') return value !== null && value > 0 && value < 1 ? 'Under a minute' : fmtSpokenDuration((value ?? 0) * 60_000);
    return `${fmtNumber(value ?? 0)} ${Math.round(value ?? 0) === 1 ? 'word' : 'words'}`;
  }

  function bucketName(bucket: ActivityBucket): string {
    if (unit === 'month') return parseLocalDay(bucket.day).toLocaleDateString([], { month: 'long', year: 'numeric' });
    if (unit === 'week' && bucket.endDay !== bucket.day) return `${fmtDay(bucket.day)} to ${fmtDay(bucket.endDay)}`;
    return fmtDayLong(bucket.day);
  }

  function axisName(bucket: ActivityBucket): string {
    if (unit === 'month') return parseLocalDay(bucket.day).toLocaleDateString([], { month: 'short', year: '2-digit' });
    if (daily.length <= 7) return parseLocalDay(bucket.day).toLocaleDateString([], { weekday: 'short' });
    return fmtDay(bucket.day);
  }

  function describeActivity(bucket: ActivityBucket): string {
    return github ? activityDescription(bucket.activity, github) : '';
  }

  /** A line that breaks where nothing was measured, instead of sloping across the gap. */
  function pacePath(x: (i: number) => number): string {
    let path = '';
    values.forEach((value, i) => {
      if (value === null) return;
      path += `${i > 0 && values[i - 1] !== null ? 'L' : 'M'}${x(i).toFixed(1)} ${y(value).toFixed(1)}`;
    });
    return path;
  }

  const activityMax = $derived(Math.max(1, ...buckets.map((bucket) => bucket.activity ?? 0)));
  const activityTotal = $derived(activity.some((count) => count !== null) ? activity.reduce<number>((sum, count) => sum + (count ?? 0), 0) : null);

  const summary = $derived(
    known.length === 0
      ? `Nothing dictated in ${rangeText}.`
      : `${TITLES[metric]} ${unit} in ${rangeText}, ${buckets.length} ${unit}s. ${showMean ? `Average ${valueLabel(mean)}.` : ''}`
        + (github ? ` ${activityRangeDescription(activityTotal, activity, github)}, on a separate scale.` : ''),
  );
</script>

<section class="activity" aria-labelledby="activity-h">
  <h2 class="sr" id="activity-h">{TITLES[metric]} {unit}</h2>

  <ChartFrame
    count={buckets.length}
    height={HEIGHT + (github ? STRIP + 14 : 0)}
    {gutter}
    plotTop={TOP}
    plot={HEIGHT}
    marked={!plain}
    start={buckets.length - 1}
    label={summary}
    valueText={(i) => `${bucketName(buckets[i])}: ${valueLabel(values[i])}${github ? `, ${describeActivity(buckets[i])}` : ''}`}
    tooltipY={(i) => y(values[i] ?? scale.min)}
    bind:active
  >
    {#snippet children({ width, band, x, active })}
      {@const bar = plain ? Math.min(34, Math.max(1.5, band * 0.8)) : Math.min(24, Math.max(1.5, band * (band < 8 ? 0.78 : 0.68)))}
      {#if plain}<text class="tick" x={width} y={-8}>{axisText(Math.max(0, ...known))}</text>{:else}{#each ticks as tick (tick)}
        <line class="grid" x1="0" x2={width - gutter} y1={y(tick)} y2={y(tick)} />
        <text class="tick" x={width} y={y(tick)} dy="0.35em">{axisText(tick)}</text>
      {/each}{/if}
      {#if metric === 'pace'}
        <path class="pace-line" pathLength="1" d={pacePath(x)} />
        {#if band >= 7}
          {#each values as value, i}{#if value !== null}<circle class="pace-dot" class:on={active === i} cx={x(i)} cy={y(value)} r={active === i ? 4.5 : 3} />{/if}{/each}
        {:else}
          <!-- Without a neighbor there is no line to draw, so the measurement needs a dot of its own. -->
          {#each values as value, i}{#if value !== null && (values[i - 1] ?? null) === null && (values[i + 1] ?? null) === null}<circle class="pace-dot" cx={x(i)} cy={y(value)} r="4" />{/if}{/each}
          {#if active !== null && values[active] !== null}<circle class="pace-dot on" cx={x(active)} cy={y(values[active] ?? 0)} r="4.5" />{/if}
        {/if}
      {:else}
        <g class:dim={active !== null}>
          {#each bars.current as height, i}
            {#if height > 0}<path class="word-bar" class:on={active === i} class:rest={!plain && values[i] !== top} d={barPath(x(i) - bar / 2, HEIGHT - height, bar, height, plain ? bar / 2 : Math.min(4, bar / 3), plain)} />{:else if plain}<circle class="none" cx={x(i)} cy={HEIGHT - 2} r={Math.min(2, bar / 2)} />{/if}
          {/each}
        </g>
      {/if}
      {#if !plain}<line class="base" x1="0" x2={width - gutter} y1={HEIGHT} y2={HEIGHT} />{/if}
      {#if github}
        {@const floor = HEIGHT + 14 + STRIP}
        {#each buckets as bucket, i}
          {#if bucket.activity !== null}
            {@const tall = bucket.activity > 0 ? Math.max(2, (bucket.activity / activityMax) * (STRIP - 4)) : 1}
            <path class="github-bar" class:on={active === i} d={barPath(x(i) - bar / 2, floor - tall, bar, tall, Math.min(2, bar / 3))} />
          {/if}
        {/each}
      {/if}
    {/snippet}
    {#snippet axis({ width, x })}
      {#each labelIndexes(buckets.length, width - gutter) as i (i)}
        <span style:transform="translateX({Math.max(18, x(i))}px) translateX(-50%)">{axisName(buckets[i])}</span>
      {/each}
    {/snippet}
    {#snippet tooltip(i)}
      {@const said = metric === 'words' && buckets[i].transcriptions > 0 ? `${fmtNumber(buckets[i].transcriptions)} ${buckets[i].transcriptions === 1 ? 'dictation' : 'dictations'}` : ''}
      <!-- Two lines at most, so it fits over the tallest bar. -->
      <strong>{valueLabel(values[i])}{#if github}<small>{bucketName(buckets[i])}</small>{/if}</strong>
      <div>{[github ? '' : bucketName(buckets[i]), said, describeActivity(buckets[i])].filter(Boolean).join(' · ')}</div>
    {/snippet}
  </ChartFrame>

  {#if github}
    <p class="chart-legend">
      <span><i class="key-words" aria-hidden="true"></i>{{ words: 'Words', saved: 'Time saved', pace: 'Pace' }[metric]}</span>
      <span><i class="key-github" aria-hidden="true"></i>{activityLabel(github)}, own scale</span>
    </p>
  {/if}
</section>

<style>
  .activity { min-width: 0; }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
  .grid { stroke: var(--line-soft); shape-rendering: crispEdges; }
  .base { stroke: var(--line-strong); shape-rendering: crispEdges; }
  .tick { fill: var(--ink-mute); font-size: 11.5px; font-variant-numeric: tabular-nums; text-anchor: end; }
  .word-bar { fill: var(--voice); transition: opacity 160ms var(--ui-ease-out); }
  .none { fill: var(--ink-faint); opacity: 0.6; }
  .dim .word-bar:not(.on) { opacity: 0.5; }
  .word-bar.rest, .dim .word-bar.rest:not(.on) { opacity: 0.5; }
  .dim .word-bar:not(.on, .rest) { opacity: 0.8; }
  .pace-line { fill: none; stroke: var(--voice); stroke-width: 2; stroke-linejoin: round; stroke-linecap: round; animation: draw 560ms var(--ui-ease-out); }
  @keyframes draw { from { stroke-dasharray: 1 1; stroke-dashoffset: 1; } to { stroke-dasharray: 1 1; stroke-dashoffset: 0; } }
  @media (prefers-reduced-motion: reduce) { .pace-line { animation: none; } .word-bar { transition: none; } }
  .pace-dot { fill: var(--voice); stroke: var(--card); stroke-width: 2; }
  .github-bar { fill: var(--ink-faint); opacity: 0.55; }
  .github-bar.on { opacity: 1; }
  .chart-legend { display: flex; flex-wrap: wrap; gap: 4px 16px; margin: var(--s-2) 0 0; color: var(--ink-mute); font-size: var(--fs-caption); }
  .chart-legend span { display: inline-flex; align-items: center; gap: 6px; }
  .chart-legend i { width: 8px; height: 8px; border-radius: 2px; }
  .key-words { background: var(--voice); }
  .key-github { background: var(--ink-faint); opacity: 0.55; }
</style>
