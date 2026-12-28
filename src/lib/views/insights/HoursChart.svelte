<script lang="ts">
  import { fmtPercent } from './analytics';
  import ChartFrame from './ChartFrame.svelte';
  import { fmtHour, fmtNumber } from './helpers';
  import { peakHour } from './story';

  let { hourly }: { hourly: number[] } = $props();

  // The day drawn as a voice: louder hours are taller, centered on one line like the app's mark.
  const HEIGHT = 120;
  let active = $state<number | null>(null);

  const hours = $derived(Array.from({ length: 24 }, (_, hour) => (hourly[hour] > 0 ? hourly[hour] : 0)));
  const total = $derived(hours.reduce((sum, n) => sum + n, 0));
  const max = $derived(Math.max(1, ...hours));
  const peak = $derived(peakHour(hours));
  /** The busiest hour and its neighbors that come close, so the color marks a stretch of day. */
  const loud = (hour: number) => peak !== null && Math.abs(hour - peak.hour) <= 1 && hours[hour] >= max * 0.6;
  const tall = (hour: number) => (hours[hour] > 0 ? Math.max(6, (hours[hour] / max) * HEIGHT) : 3);
  const span = (hour: number) => `${fmtHour(hour)} to ${fmtHour((hour + 1) % 24)}`;
</script>

<ChartFrame
  count={24}
  height={HEIGHT}
  start={peak?.hour ?? 12}
  label="Words by hour of the day.{peak ? ` Busiest from ${span(peak.hour)}.` : ''}"
  valueText={(hour) => `${span(hour)}: ${fmtNumber(hours[hour])} words`}
  tooltipY={(hour) => (HEIGHT - tall(hour)) / 2}
  bind:active
>
  {#snippet children({ band, x, active })}
    {@const bar = Math.min(12, Math.max(3, band * 0.44))}
    {#each hours as words, hour (hour)}
      <rect
        class="hour"
        class:loud={loud(hour)}
        class:quiet={words === 0}
        class:on={active === hour}
        x={x(hour) - bar / 2}
        y={(HEIGHT - tall(hour)) / 2}
        width={bar}
        height={tall(hour)}
        rx={Math.min(bar, tall(hour)) / 2}
      />
    {/each}
  {/snippet}
  {#snippet axis({ x })}
    {#each [0, 6, 12, 18] as hour (hour)}
      <span style:transform="translateX({x(hour)}px) translateX(-50%)" class:first={hour === 0}>{hour === 12 ? 'Noon' : fmtHour(hour)}</span>
    {/each}
  {/snippet}
  {#snippet tooltip(hour)}
    <strong>{fmtNumber(hours[hour])} {hours[hour] === 1 ? 'word' : 'words'}</strong>
    {#if total > 0 && hours[hour] > 0}<div>{fmtPercent(hours[hour] / total)} of the total</div>{/if}
    <div>{span(hour)}</div>
  {/snippet}
</ChartFrame>

<style>
  .hour { fill: var(--ink-faint); opacity: 0.6; }
  .hour.quiet { opacity: 0.3; }
  .hour.loud { fill: var(--voice); opacity: 1; }
  .hour.on { opacity: 1; }
  .hour.on:not(.loud) { fill: var(--ink-soft); }
  .first { margin-left: 8px; }
</style>
