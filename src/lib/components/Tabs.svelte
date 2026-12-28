<script lang="ts" generics="T extends string">
  import { motionMs, MOTION_MS } from '../motion';

  let {
    value,
    tabs,
    label,
    onchange,
    tabClass = '',
    controls,
  }: {
    value: T;
    tabs: { value: T; label: string; count?: number; alert?: boolean }[];
    label: string;
    onchange: (value: T) => void;
    tabClass?: string;
    /** Id of the panel these tabs switch. */
    controls?: string;
  } = $props();

  let root = $state<HTMLDivElement | null>(null);

  function onkeydown(event: KeyboardEvent) {
    const index = tabs.findIndex((tab) => tab.value === value);
    const next = event.key === 'ArrowRight' ? index + 1 : event.key === 'ArrowLeft' ? index - 1 : event.key === 'Home' ? 0 : event.key === 'End' ? tabs.length - 1 : null;
    if (next === null) return;
    event.preventDefault();
    const target = (next + tabs.length) % tabs.length;
    root?.querySelectorAll<HTMLElement>('[role="tab"]')[target]?.focus();
    onchange(tabs[target].value);
  }

  /** Slide the underline from the tab that had it, using a transform only. */
  let last: { left: number; width: number } | null = null;
  function underline(node: HTMLElement) {
    const tab = node.parentElement!;
    const mark = { left: tab.offsetLeft, width: tab.offsetWidth };
    if (last?.width && mark.width) {
      node.animate(
        [{ transform: `translateX(${last.left - mark.left}px) scaleX(${last.width / mark.width})` }, { transform: 'none' }],
        { duration: motionMs(MOTION_MS.base), easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
      );
    }
    last = mark;
    // In a narrow window the row scrolls, so bring the chosen tab all the way into view.
    const row = tab.parentElement!;
    const [box, view] = [tab.getBoundingClientRect(), row.getBoundingClientRect()];
    if (box.left < view.left) row.scrollLeft -= view.left - box.left;
    else if (box.right > view.right) row.scrollLeft += box.right - view.right;
  }
</script>

<div bind:this={root} class="tabs" role="tablist" aria-label={label} tabindex="-1" {onkeydown}>
  {#each tabs as tab (tab.value)}
    {@const active = tab.value === value}
    <button type="button" class="tab {tabClass}" class:active role="tab" aria-selected={active} aria-controls={controls} tabindex={active ? 0 : -1} onclick={() => onchange(tab.value)}>
      {tab.label}{#if tab.count !== undefined}<span class="tab-count" class:alert={tab.alert}>{tab.count}</span>{/if}
      {#if active}<span class="tab-line" aria-hidden="true" use:underline></span>{/if}
    </button>
  {/each}
</div>

<style>
  .tabs { display: flex; gap: clamp(12px, 2.4vw, var(--s-5)); overflow-x: auto; scrollbar-width: none; border-bottom: 1px solid var(--line); }
  .tabs:focus { outline: none; }
  .tab { position: relative; display: inline-flex; align-items: center; gap: 6px; flex: 0 0 auto; min-height: 36px; padding: 0; border: 0; background: transparent; color: var(--ink-mute); font-size: 13.5px; font-weight: 500; white-space: nowrap; transition: color var(--ui-duration-fast) var(--ui-ease-out); }
  .tab:hover, .tab.active { color: var(--ink-strong); }
  .tab:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; border-radius: 4px; }
  .tab-line { position: absolute; left: 0; right: 0; bottom: 0; height: 2px; border-radius: 2px 2px 0 0; background: var(--ink); transform-origin: left; }
  .tab-count { min-width: 18px; padding: 1px 5px; border-radius: var(--r-full); background: var(--paper-3); color: var(--ink-soft); font-size: var(--fs-caption); font-variant-numeric: tabular-nums; text-align: center; }
  .tab-count.alert { background: var(--danger-bg); color: var(--danger); }
  :global(.app[data-android='true']) .tab { min-height: 48px; font-size: 15px; }
</style>
