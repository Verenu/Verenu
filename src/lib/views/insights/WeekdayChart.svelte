<script lang="ts">
  import { peakWeekday, weekdayStats, WEEKDAY_LONG, WEEKDAY_ORDER, WEEKDAY_SHORT } from './analytics';
  import ChartFrame from './ChartFrame.svelte';
  import { fmtNumber } from './helpers';
  import { barPath } from './story';
  import type { InsightsDay } from './types';

  let { daily }: { daily: InsightsDay[] } = $props();

  const HEIGHT = 120;
  let active = $state<number | null>(null);
  const stats = $derived(weekdayStats(daily));
  const slots = $derived(WEEKDAY_ORDER.map((weekday) => stats[weekday]));
  const max = $derived(Math.max(1, ...slots.map((slot) => slot.average)));
  const peak = $derived(peakWeekday(stats)?.weekday ?? null);
  const tall = (i: number) => (slots[i].average > 0 ? Math.max(4, (slots[i].average / max) * (HEIGHT - 4)) : 0);
</script>

<ChartFrame
  count={7}
  height={HEIGHT}
  label="Average words by weekday.{peak !== null ? ` ${WEEKDAY_LONG[peak]} is highest.` : ''}"
  valueText={(i) => `${WEEKDAY_LONG[slots[i].weekday]}: ${fmtNumber(slots[i].average)} words on average`}
  tooltipY={(i) => HEIGHT - tall(i)}
  bind:active
>
  {#snippet children({ width, band, x, active })}
    {@const bar = Math.min(24, band * 0.56)}
    {#each slots as slot, i (slot.weekday)}
      {#if slot.average > 0}<path class="bar" class:peak={slot.weekday === peak} class:on={active === i} d={barPath(x(i) - bar / 2, HEIGHT - tall(i), bar, tall(i))} />{/if}
    {/each}
    <line x1="0" x2={width} y1={HEIGHT} y2={HEIGHT} />
  {/snippet}
  {#snippet axis({ x })}
    {#each slots as slot, i (slot.weekday)}<span style:transform="translateX({x(i)}px) translateX(-50%)">{WEEKDAY_SHORT[slot.weekday]}</span>{/each}
  {/snippet}
  {#snippet tooltip(i)}
    <strong>{fmtNumber(slots[i].average)} words</strong>
    <div>Average {WEEKDAY_LONG[slots[i].weekday]}</div>
  {/snippet}
</ChartFrame>

<style>
  .bar { fill: var(--ink-faint); opacity: 0.6; }
  .bar.peak { fill: var(--voice); opacity: 1; }
  .bar.on { opacity: 1; }
  .bar.on:not(.peak) { fill: var(--ink-soft); }
  line { stroke: var(--line-strong); shape-rendering: crispEdges; }
</style>
