<script lang="ts">
  import { fmtPercent } from './analytics';
  import { phone } from '../../phone/phone.svelte';
  import ChartFrame from './ChartFrame.svelte';
  import { growing } from './chartMotion.svelte';
  import { fmtHour, fmtNumber } from './helpers';
  import { barPath, peakHour } from './story';

  let { hourly }: { hourly: number[] } = $props();

  const HEIGHT = 120;
  let active = $state<number | null>(null);

  const hours = $derived(Array.from({ length: 24 }, (_, hour) => (hourly[hour] > 0 ? hourly[hour] : 0)));
  const total = $derived(hours.reduce((sum, n) => sum + n, 0));
  const max = $derived(Math.max(1, ...hours));
  const peak = $derived(peakHour(hours));
  /** The busiest hour and its neighbors that come close, so the color marks a stretch of day. */
  const loud = (hour: number) => peak !== null && Math.abs(hour - peak.hour) <= 1 && hours[hour] >= max * 0.6;
  const tall = (hour: number) => (hours[hour] > 0 ? Math.max(3, (hours[hour] / max) * (HEIGHT - 4)) : 0);
  const bars = growing(() => hours.map((_, hour) => tall(hour)));
  const span = (hour: number) => `${fmtHour(hour)} to ${fmtHour((hour + 1) % 24)}`;
</script>

<ChartFrame
  count={24}
  height={HEIGHT}
  small={!phone.on}
  start={peak?.hour ?? 12}
  label="Words by hour of the day.{peak ? ` Busiest from ${span(peak.hour)}.` : ''}"
  valueText={(hour) => `${span(hour)}: ${fmtNumber(hours[hour])} words`}
  tooltipY={(hour) => HEIGHT - tall(hour)}
  bind:active
>
  {#snippet children({ width, band, x, active })}
    {@const bar = Math.min(24, Math.max(3, band * 0.68))}
    {#each bars.current as height, hour (hour)}
      {#if height > 0}<path class="bar" class:peak={loud(hour)} class:on={active === hour} d={barPath(x(hour) - bar / 2, HEIGHT - height, bar, height, Math.min(4, bar / 3))} />{/if}
    {/each}
    <line x1="0" x2={width} y1={HEIGHT} y2={HEIGHT} />
  {/snippet}
  {#snippet axis({ x })}
    {#each [0, 6, 12, 18] as hour (hour)}
      <span style:transform="translateX({hour === 0 ? 0 : x(hour)}px) translateX({hour === 0 ? 0 : -50}%)">{hour === 12 ? 'Noon' : fmtHour(hour)}</span>
    {/each}
  {/snippet}
  {#snippet tooltip(hour)}
    <strong>{fmtNumber(hours[hour])} {hours[hour] === 1 ? 'word' : 'words'}</strong>
    {#if total > 0 && hours[hour] > 0}<div>{span(hour)} · {fmtPercent(hours[hour] / total)}</div>{:else}<div>{span(hour)}</div>{/if}
  {/snippet}
</ChartFrame>

<style>
  .bar { fill: var(--voice); opacity: 0.4; transition: opacity 160ms var(--ui-ease-out); }
  .bar.peak { opacity: 1; }
  .bar.on { opacity: 0.8; }
  .bar.on.peak { opacity: 1; }
  line { stroke: var(--line-strong); shape-rendering: crispEdges; }
</style>
