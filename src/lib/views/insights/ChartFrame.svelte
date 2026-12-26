<script lang="ts">
  import type { Snippet } from 'svelte';
  import ChartTooltip from './ChartTooltip.svelte';

  /**
   * The part every bar chart here shares: equal bands across a measured width, one tab stop,
   * arrow keys that do what hovering does, and a tooltip that stays inside the chart.
   */
  let {
    count,
    height,
    label,
    valueText,
    gutter = 0,
    start = 0,
    active = $bindable(null),
    tooltipY = () => 0,
    children,
    tooltip,
    axis,
    class: className = '',
  }: {
    count: number;
    height: number;
    /** What the chart shows, for a screen reader. */
    label: string;
    valueText: (index: number) => string;
    /** Space kept at the left for value labels. */
    gutter?: number;
    /** Where the keyboard starts before anything was picked. */
    start?: number;
    active?: number | null;
    tooltipY?: (index: number) => number;
    children: Snippet<[{ width: number; band: number; x: (index: number) => number; active: number | null }]>;
    tooltip: Snippet<[number]>;
    /** Labels under the plot. They get the same scale. */
    axis?: Snippet<[{ width: number; x: (index: number) => number }]>;
    class?: string;
  } = $props();

  let width = $state(720);
  let last = $state(0);
  const band = $derived(count > 0 ? Math.max(0, width - gutter) / count : 0);
  /** Middle of a band. */
  const x = (index: number) => gutter + band * (index + 0.5);
  const clamp = (index: number) => Math.max(0, Math.min(count - 1, index));
  const current = $derived(count > 0 ? clamp(active ?? last ?? start) : 0);
  const shown = $derived(clamp(active ?? last));
  let touchTimer: ReturnType<typeof setTimeout> | undefined;

  $effect(() => { last = start; });
  $effect(() => () => clearTimeout(touchTimer));

  function select(index: number) {
    clearTimeout(touchTimer);
    active = clamp(index);
    last = active;
  }

  function onpointer(event: PointerEvent) {
    if (count === 0 || band === 0) return;
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    select(Math.floor((event.clientX - rect.left - gutter) / band));
  }

  function onpointerleave(event: PointerEvent) {
    clearTimeout(touchTimer);
    // A finger leaves the moment it lifts, so keep what was tapped long enough to read.
    if (event.pointerType === 'touch') touchTimer = setTimeout(() => { active = null; }, 2500);
    else active = null;
  }

  function onkeydown(event: KeyboardEvent) {
    if (count === 0) return;
    if (event.key === 'Escape' && active !== null) {
      event.stopPropagation();
      active = null;
      return;
    }
    const steps: Record<string, number> = {
      ArrowRight: current + 1, ArrowUp: current + 1, ArrowLeft: current - 1, ArrowDown: current - 1,
      PageUp: current + 7, PageDown: current - 7, Home: 0, End: count - 1,
    };
    const next = steps[event.key];
    if (next === undefined) return;
    event.preventDefault();
    select(next);
  }
</script>

<div
  class="plot {className}"
  role="slider"
  tabindex={count > 0 ? 0 : undefined}
  aria-label="{label} Use the arrow keys to explore."
  aria-valuemin={0}
  aria-valuemax={Math.max(0, count - 1)}
  aria-valuenow={current}
  aria-valuetext={count > 0 ? valueText(current) : undefined}
  bind:clientWidth={width}
  {onkeydown}
  onfocus={(event) => { if (active === null && event.currentTarget.matches(':focus-visible')) select(current); }}
  onblur={() => { active = null; }}
  onpointermove={onpointer}
  onpointerdown={onpointer}
  {onpointerleave}
>
  <svg {width} {height} aria-hidden="true">{@render children({ width, band, x, active })}</svg>
  {#if axis}<div class="axis" aria-hidden="true">{@render axis({ width, x })}</div>{/if}
  {#if count > 0}
    <ChartTooltip x={x(shown)} y={tooltipY(shown)} visible={active !== null} boundsWidth={width}>{@render tooltip(shown)}</ChartTooltip>
  {/if}
</div>

<style>
  .plot { position: relative; min-width: 0; touch-action: pan-y; }
  .plot:focus { outline: none; }
  .plot:focus-visible { outline: 2px solid var(--accent); outline-offset: 6px; border-radius: 4px; }
  svg { display: block; max-width: 100%; overflow: visible; }
  .axis { position: relative; height: 18px; margin-top: 6px; color: var(--ink-mute); font-size: var(--fs-caption); font-variant-numeric: tabular-nums; }
  .axis :global(span) { position: absolute; top: 0; left: 0; white-space: nowrap; }
</style>
