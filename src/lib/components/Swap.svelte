<script lang="ts">
  import type { Snippet } from 'svelte';
  import { quartOut } from 'svelte/easing';
  import { MOTION_MS, MOTION_PX, motionMs, motionPx, reducedMotionEnabled } from '../motion';

  /**
   * One place that shows one thing or another. When `view` changes, the old content is gone at once, like a page that
   * is left, the new one comes in, and the box moves from the one height to the other, so what is below never jumps.
   */
  let { view, children }: { view: string; children: Snippet } = $props();

  let box = $state<HTMLElement | null>(null);
  let shown: string | null = null;
  let running: Animation | null = null;
  let from = 0;

  // The height it has right now, which halfway through a change is neither of the two.
  $effect.pre(() => { if (view !== shown && box) from = box.getBoundingClientRect().height; });
  $effect(() => {
    if (view === shown) return;
    const first = shown === null;
    shown = view;
    if (first || !box || reducedMotionEnabled() || !box.animate) return;
    running?.cancel();
    const to = box.getBoundingClientRect().height;
    if (Math.abs(to - from) < 1) return;
    running = box.animate([{ height: `${from}px`, overflow: 'clip' }, { height: `${to}px`, overflow: 'clip' }], { duration: MOTION_MS.panel, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' });
  });

  const arrive = (_node: Element) => ({
    duration: motionMs(MOTION_MS.panel),
    easing: quartOut,
    css: (t: number, u: number) => `opacity:${0.25 + 0.75 * t}; transform: translate3d(0, ${u * motionPx(MOTION_PX.panel)}px, 0);`,
  });
  /** Out of the flow at once, so the box can already measure the new content. */
  const leave = (node: HTMLElement) => {
    node.inert = true;
    node.style.cssText += 'position:absolute; inset:0 0 auto; visibility:hidden;';
    return { duration: 0 };
  };
</script>

<div class="swap" bind:this={box}>
  {#key view}<div class="side" in:arrive out:leave>{@render children()}</div>{/key}
</div>

<style>
  .swap { position: relative; }
  /* Margins of what is inside count toward the height. */
  .side { display: flow-root; }
</style>
