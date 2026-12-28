<script lang="ts">
  let {
    x,
    y,
    visible,
    following,
    boundsWidth = 0,
    oneline = false,
    below = false,
    width = $bindable(0),
    children,
  }: { x: number; y: number; visible: boolean; following: boolean; boundsWidth?: number; oneline?: boolean; below?: boolean; width?: number; children?: import('svelte').Snippet } = $props();

  // `oneline` puts the parts side by side where they fit. `below` hangs the box under `y` instead of over it.

  /** Text of about the same length gets the same box, so between most bars only the place changes. */
  const boxed = (natural: number) => Math.min(Math.ceil(natural / 16) * 16, boundsWidth > 0 ? Math.floor(boundsWidth) : Infinity);
  /** A box that has to grow does so at once, because its new text is already there. One that shrinks takes its time. */
  let grew = $state(false);
  function measure(natural: number) {
    const next = boxed(natural);
    grew = next > width;
    width = next;
  }

  const left = $derived((boundsWidth > 0 ? Math.max(width / 2, Math.min(x, boundsWidth - width / 2)) : x) - width / 2);
</script>

<!-- One element that moves, so hovering across a chart never adds or removes nodes. -->
<div
  class="chart-tooltip"
  class:visible
  class:following
  class:grew
  style:transform="translate3d({left}px, {below ? `${y + 8}px` : `calc(${Math.max(0, y)}px - 100% - 8px)`}, 0)"
  style:width={width > 0 ? `${width}px` : undefined}
  aria-hidden="true"
>
  <div class="body" class:oneline bind:offsetWidth={null, measure} style:max-width={boundsWidth > 0 ? `${boundsWidth}px` : undefined}>{@render children?.()}</div>
</div>

<style>
  .chart-tooltip {
    position: absolute;
    top: 0;
    left: 0;
    overflow: hidden;
    border-radius: var(--r-sm);
    background: var(--bg-elev);
    box-shadow: 0 0 0 1px var(--line-strong), var(--shadow-popover);
    pointer-events: none;
    opacity: 0;
    z-index: 5;
    transition: opacity 140ms var(--ui-ease-out);
  }

  .chart-tooltip.visible { opacity: 1; }
  /* The box and its width move together, so it stays centered on its bar while the text in it changes. */
  @media (prefers-reduced-motion: no-preference) {
    .chart-tooltip.following { transition: opacity 140ms var(--ui-ease-out), transform 240ms var(--ui-ease-out), width 240ms var(--ui-ease-out); }
    .chart-tooltip.following.grew { transition: opacity 140ms var(--ui-ease-out), transform 240ms var(--ui-ease-out); }
  }

  .body {
    box-sizing: border-box;
    width: max-content;
    padding: 6px 10px 7px;
    color: var(--ink-mute);
    font-size: var(--fs-caption);
    line-height: 1.45;
    white-space: nowrap;
  }

  .oneline { display: flex; flex-wrap: wrap; align-items: baseline; column-gap: 8px; }

  .chart-tooltip :global(strong) {
    display: block;
    color: var(--ink-strong);
    font-size: var(--fs-body);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }

  .chart-tooltip :global(small) { margin-left: 8px; color: var(--ink-mute); font-size: var(--fs-caption); font-weight: 400; }

  @media (prefers-reduced-motion: reduce) {
    .chart-tooltip { transition: opacity 80ms linear; }
  }
</style>
