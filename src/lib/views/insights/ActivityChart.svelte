<script lang="ts">
  import Segmented from '../../components/Segmented.svelte';
  import ChartFrame from './ChartFrame.svelte';
  import { activityDescription, activityLabel, activityRangeDescription, alignActivity, type GithubSnapshot } from './github';
  import { fmtCompact, fmtDay, fmtDayLong, fmtNumber, niceCeiling, parseLocalDay } from './helpers';
  import { barPath, bucketDays, chartUnit, fmtSpokenDuration, labelIndexes, metricValue, niceBand, type ActivityBucket, type ChartMetric } from './story';
  import type { InsightsDay } from './types';

  let {
    daily,
    metric,
    onmetric,
    github = null,
    rangeText,
  }: {
    daily: InsightsDay[];
    metric: ChartMetric;
    onmetric: (metric: ChartMetric) => void;
    github?: GithubSnapshot | null;
    /** "the last 30 days" */
    rangeText: string;
  } = $props();

  const HEIGHT = 190;
  const TOP = 8;
  const STRIP = 34;
  const METRICS: { value: ChartMetric; label: string }[] = [
    { value: 'words', label: 'Words' },
    { value: 'time', label: 'Time' },
    { value: 'pace', label: 'Pace' },
  ];
  const TITLES: Record<ChartMetric, string> = { words: 'Words per', time: 'Speaking time per', pace: 'Pace per' };

  let active = $state<number | null>(null);

  const unit = $derived(chartUnit(daily.length));
  const activity = $derived(alignActivity(daily, github));
  const buckets = $derived(bucketDays(daily, unit, activity));
  const values = $derived(buckets.map((bucket) => metricValue(bucket, metric)));
  const known = $derived(values.filter((value): value is number => value !== null));
  const scale = $derived(metric === 'pace' ? niceBand(known) : { min: 0, max: niceCeiling(Math.max(0, ...known)) });
  const y = (value: number) => TOP + (HEIGHT - TOP) * (1 - (value - scale.min) / (scale.max - scale.min));
  const ticks = $derived([scale.max, (scale.max + scale.min) / 2, ...(scale.min > 0 ? [scale.min] : [])]);

  /** Mean of what the bars show. Pace is weighted by time, so short days do not skew it. */
  const mean = $derived.by(() => {
    if (metric !== 'pace') return known.length ? known.reduce((sum, value) => sum + value, 0) / known.length : 0;
    const measured = daily.filter((day) => day.words > 0 && day.speaking_ms > 0);
    const ms = measured.reduce((sum, day) => sum + day.speaking_ms, 0);
    return ms > 0 ? measured.reduce((sum, day) => sum + day.words, 0) / (ms / 60_000) : 0;
  });
  const showMean = $derived(known.filter((value) => value > 0).length >= 3 && mean > 0);

  function axisText(value: number): string {
    if (metric === 'time') {
      if (scale.max >= 120) return `${Number((value / 60).toFixed(1))} h`;
      return `${Number(value.toFixed(1))} min`;
    }
    if (value < 10_000) return fmtNumber(value);
    const { value: short, suffix } = fmtCompact(value);
    return `${short.replace(/\.0$/, '')}${suffix}`;
  }
  const gutter = $derived(Math.max(...ticks.map((tick) => axisText(tick).length)) * 6.6 + 14);

  function valueLabel(value: number | null): string {
    if (metric === 'pace') return value === null ? 'No speech measured' : `${fmtNumber(value)} words a minute`;
    if (metric === 'time') return value !== null && value > 0 && value < 1 ? 'Under a minute' : fmtSpokenDuration((value ?? 0) * 60_000);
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
  <header>
    <div>
      <h2 class="ui-group-title" id="activity-h">{TITLES[metric]} {unit}</h2>
      {#if showMean}
        <p class="mean"><span class="mean-key" aria-hidden="true"></span>Average {valueLabel(mean)}</p>
      {/if}
    </div>
    <Segmented value={metric} options={METRICS} label="Show in chart" onchange={onmetric} />
  </header>

  <ChartFrame
    count={buckets.length}
    height={HEIGHT + (github ? STRIP + 14 : 0)}
    {gutter}
    start={buckets.length - 1}
    label={summary}
    valueText={(i) => `${bucketName(buckets[i])}: ${valueLabel(values[i])}${github ? `, ${describeActivity(buckets[i])}` : ''}`}
    tooltipY={(i) => y(values[i] ?? scale.min)}
    bind:active
  >
    {#snippet children({ width, band, x, active })}
      {@const bar = Math.min(24, Math.max(1.5, band * (band < 8 ? 0.78 : 0.64)))}
      {#each ticks as tick (tick)}
        <line class="grid" x1={gutter} x2={width} y1={y(tick)} y2={y(tick)} />
        <text class="tick" x={gutter - 10} y={y(tick)} dy="0.35em">{axisText(tick)}</text>
      {/each}
      {#if metric === 'pace'}
        <path class="pace-line" d={pacePath(x)} />
        {#if band >= 7}
          {#each values as value, i}{#if value !== null}<circle class="pace-dot" class:on={active === i} cx={x(i)} cy={y(value)} r={active === i ? 4.5 : 3} />{/if}{/each}
        {:else if active !== null && values[active] !== null}
          <circle class="pace-dot on" cx={x(active)} cy={y(values[active] ?? 0)} r="4.5" />
        {/if}
      {:else}
        <g class:dim={active !== null}>
          {#each values as value, i}
            {#if (value ?? 0) > 0}<path class="word-bar" class:on={active === i} d={barPath(x(i) - bar / 2, Math.min(y(value ?? 0), HEIGHT - 2), bar, Math.max(2, HEIGHT - y(value ?? 0)), Math.min(4, bar / 3))} />{/if}
          {/each}
        </g>
      {/if}
      <line class="base" x1={gutter} x2={width} y1={HEIGHT} y2={HEIGHT} />
      {#if showMean}<line class="mean-line" x1={gutter} x2={width} y1={y(mean)} y2={y(mean)} />{/if}
      {#if github}
        {@const floor = HEIGHT + 14 + STRIP}
        {#each buckets as bucket, i}
          {#if bucket.activity !== null}
            {@const tall = bucket.activity > 0 ? Math.max(2, (bucket.activity / activityMax) * (STRIP - 4)) : 1}
            <rect class="github-bar" class:on={active === i} x={x(i) - bar / 2} y={floor - tall} width={bar} height={tall} rx={Math.min(2, tall / 2)} />
          {/if}
        {/each}
      {/if}
    {/snippet}
    {#snippet axis({ width, x })}
      {#each labelIndexes(buckets.length, width - gutter) as i (i)}
        <span style:transform="translateX({Math.min(x(i), width - 20)}px) translateX(-50%)">{axisName(buckets[i])}</span>
      {/each}
    {/snippet}
    {#snippet tooltip(i)}
      <strong>{valueLabel(values[i])}</strong>
      {#if metric === 'words' && buckets[i].transcriptions > 0}<div>{fmtNumber(buckets[i].transcriptions)} {buckets[i].transcriptions === 1 ? 'dictation' : 'dictations'}</div>{/if}
      {#if github}<div>{describeActivity(buckets[i])}</div>{/if}
      <div>{bucketName(buckets[i])}</div>
    {/snippet}
  </ChartFrame>

  {#if github}
    <p class="chart-legend">
      <span><i class="key-words" aria-hidden="true"></i>{METRICS.find((option) => option.value === metric)?.label}</span>
      <span><i class="key-github" aria-hidden="true"></i>{activityLabel(github)}, own scale</span>
    </p>
  {/if}
</section>

<style>
  .activity { min-width: 0; padding: var(--s-4) var(--s-5) var(--s-3); }
  header { display: flex; flex-wrap: wrap; align-items: flex-start; justify-content: space-between; gap: var(--s-2) var(--s-4); margin-bottom: var(--s-5); }
  .mean { display: flex; align-items: center; gap: 7px; margin: 1px 0 0; color: var(--ink-mute); font-size: var(--fs-small); font-variant-numeric: tabular-nums; }
  .mean-key { width: 16px; border-top: 1.5px dashed var(--ink-faint); }
  .grid { stroke: var(--line-soft); shape-rendering: crispEdges; }
  .base { stroke: var(--line-strong); shape-rendering: crispEdges; }
  .mean-line { stroke: var(--ink-faint); stroke-dasharray: 3 4; shape-rendering: crispEdges; }
  .tick { fill: var(--ink-mute); font-size: 11.5px; font-variant-numeric: tabular-nums; text-anchor: end; }
  .word-bar { fill: var(--voice); }
  .dim .word-bar:not(.on) { opacity: 0.4; }
  .pace-line { fill: none; stroke: var(--voice); stroke-width: 2; stroke-linejoin: round; stroke-linecap: round; }
  .pace-dot { fill: var(--voice); stroke: var(--card); stroke-width: 2; }
  .github-bar { fill: var(--ink-faint); opacity: 0.55; }
  .github-bar.on { opacity: 1; }
  .chart-legend { display: flex; flex-wrap: wrap; gap: 4px 16px; margin: var(--s-2) 0 0; color: var(--ink-mute); font-size: var(--fs-caption); }
  .chart-legend span { display: inline-flex; align-items: center; gap: 6px; }
  .chart-legend i { width: 8px; height: 8px; border-radius: 2px; }
  .key-words { background: var(--voice); }
  .key-github { background: var(--ink-faint); opacity: 0.55; }
  @container insights (max-width: 520px) { .activity { padding: var(--s-4) var(--s-4) var(--s-3); } }
</style>
