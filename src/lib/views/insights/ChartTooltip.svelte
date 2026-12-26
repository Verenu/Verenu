<script lang="ts">
  let {
    x,
    y,
    visible,
    boundsWidth = 0,
    children,
  }: { x: number; y: number; visible: boolean; boundsWidth?: number; children?: import('svelte').Snippet } = $props();
  let width = $state(0);
  const left = $derived(boundsWidth > 0
    ? Math.max(width / 2, Math.min(x, boundsWidth - width / 2))
    : x);
</script>

<!-- One element that moves, so hovering across a chart never adds or removes nodes. -->
<div
  class="chart-tooltip"
  class:visible
  bind:offsetWidth={width}
  style:transform="translate(calc({left}px - 50%), calc({Math.max(0, y)}px - 100% - 8px))"
  style:max-width={boundsWidth > 0 ? `${boundsWidth}px` : undefined}
  aria-hidden="true"
>
  {@render children?.()}
</div>

<style>
  .chart-tooltip {
    position: absolute;
    top: 0;
    left: 0;
    box-sizing: border-box;
    width: max-content;
    padding: 6px 10px 7px;
    border: 1px solid var(--line-strong);
    border-radius: var(--r-sm);
    background: var(--bg-elev);
    box-shadow: var(--shadow-popover);
    color: var(--ink-mute);
    font-size: var(--fs-caption);
    line-height: 1.4;
    pointer-events: none;
    opacity: 0;
    z-index: 5;
    transition: opacity 80ms var(--ui-ease-out);
  }

  .chart-tooltip.visible { opacity: 1; }

  .chart-tooltip :global(strong) {
    display: block;
    color: var(--ink-strong);
    font-size: var(--fs-body);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }

  @media (prefers-reduced-motion: reduce) {
    .chart-tooltip { transition-duration: 1ms; }
  }
</style>
