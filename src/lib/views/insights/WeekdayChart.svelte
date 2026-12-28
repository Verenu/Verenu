<script lang="ts">
  import { peakWeekday, weekdayStats, WEEKDAY_LONG, WEEKDAY_ORDER, WEEKDAY_SHORT } from './analytics';
  import { phone } from '../../phone/phone.svelte';
  import ChartFrame from './ChartFrame.svelte';
  import { growing } from './chartMotion.svelte';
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
  const bars = growing(() => slots.map((_, i) => tall(i)));
</script>

<ChartFrame
  count={7}
  height={HEIGHT}
  small={!phone.on}
  label="Average words by weekday.{peak !== null ? ` ${WEEKDAY_LONG[peak]} is highest.` : ''}"
  valueText={(i) => `${WEEKDAY_LONG[slots[i].weekday]}: ${fmtNumber(slots[i].average)} words on average`}
  tooltipY={(i) => HEIGHT - tall(i)}
  bind:active
>
  {#snippet children({ width, band, x, active })}
    {@const bar = Math.min(phone.on ? 28 : 24, band * 0.56)}
    {#each slots as slot, i (slot.weekday)}
      {#if bars.current[i] > 0}<path class="bar" class:peak={slot.weekday === peak} class:on={active === i} d={barPath(x(i) - bar / 2, HEIGHT - bars.current[i], bar, bars.current[i])} />{/if}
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
  .bar { fill: var(--voice); opacity: 0.4; transition: opacity 160ms var(--ui-ease-out); }
  .bar.peak { opacity: 1; }
  .bar.on { opacity: 0.8; }
  .bar.on.peak { opacity: 1; }
  line { stroke: var(--line-strong); shape-rendering: crispEdges; }
</style>
