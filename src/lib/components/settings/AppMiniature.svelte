<script lang="ts">
  import type { icons } from '../../icons';
  import { isAndroid } from '../../platform';
  import Brand from '../layout/Brand.svelte';
  import Icon from '../Icon.svelte';
  import PageHeader from '../PageHeader.svelte';

  /**
   * A corner of Insights drawn small from the app's own components and theme tokens, so a card shows every kind of
   * color a theme sets. It is a picture: inert, hidden from assistive technology, and still. `blank` keeps the space
   * without drawing anything in it.
   */
  let { blank = false }: { blank?: boolean } = $props();

  const nav: { label: string; icon: keyof typeof icons }[] = [
    { label: 'Home', icon: 'home' },
    { label: 'Insights', icon: 'chart' },
    { label: 'Style', icon: 'pencil' },
  ];
  const days = [32, 26, 54, 69, 78, 72, 81, 40, 35, 68, 84, 92];
  // All bars as one shape, so the chart is one element.
  const bars = `polygon(${days.flatMap((value, index) => {
    const step = 100 / days.length;
    const [left, right, top] = [index * step + step * 0.12, (index + 1) * step - step * 0.12, 100 - value];
    return [`${left}% 100%`, `${left}% ${top}%`, `${right}% ${top}%`, `${right}% 100%`];
  }).join(',')})`;
</script>

<div class="mini" class:phone={isAndroid} inert aria-hidden="true">
  {#if !blank}
    <div class="scene">
      {#if !isAndroid}
        <div class="side">
          <Brand />
          <div class="list">
            {#each nav as item (item.label)}
              <span class="item" class:active={item.icon === 'chart'}><Icon name={item.icon} /><span>{item.label}</span></span>
            {/each}
          </div>
        </div>
      {/if}
      <div class="page">
        <PageHeader title="Insights" />
        <span class="caption">Words</span>
        <strong class="ui-num">59,570</strong>
        <div class="bars" style:clip-path={bars}></div>
      </div>
    </div>
  {/if}
</div>

<style>
  .mini {
    background: var(--paper);
    --mini-w: 400;
    --mini-h: 236;
    --native-titlebar-height: 32px;
    --native-chrome-below-clearance: 0px;
    aspect-ratio: var(--mini-w) / var(--mini-h);
    contain: strict;
    container-type: inline-size;
    overflow: hidden;
    pointer-events: none;
    user-select: none;
    width: 100%;
  }
  .mini.phone { --mini-w: 300; --mini-h: 210; }

  /* Laid out at full size and scaled as one still picture. tan(atan2()) turns two lengths into a plain number. */
  .scene {
    background: var(--paper);
    color: var(--ink);
    display: flex;
    font-family: var(--sans);
    height: calc(var(--mini-h) * 1px);
    overflow: hidden;
    transform: scale(tan(atan2(100cqw, calc(var(--mini-w) * 1px))));
    transform-origin: 0 0;
    width: calc(var(--mini-w) * 1px);
  }

  .side { background: var(--sidebar-bg); border-right: 1px solid var(--line); display: flex; flex: 0 0 124px; flex-direction: column; min-width: 0; }
  .list { display: flex; flex-direction: column; gap: 2px; padding: 14px 6px 0; }
  .item { align-items: center; border-radius: var(--r-sm); color: var(--ink-soft); display: flex; font-size: 13px; font-weight: 450; gap: 8px; height: 32px; line-height: 20px; padding: 0 8px; }
  .item > :global(svg) { color: var(--ink-mute); flex: none; }
  .item.active { background: var(--control-active); color: var(--ink); font-weight: 550; }
  .item.active > :global(svg) { color: var(--ink); }

  .page { flex: 1; min-width: 0; padding: 18px 18px 0; }
  .page :global(.ui-page-head) { flex-wrap: nowrap; margin-bottom: 12px; }
  .page :global(.ui-page-title) { font-size: 20px; }
  .caption { color: var(--ink-mute); display: block; font-size: var(--fs-small); }
  strong { display: block; font-size: 22px; font-weight: 620; letter-spacing: -0.02em; line-height: 1.3; }
  .bars { background: var(--voice); height: 104px; margin-top: 12px; }
</style>
