import { untrack } from 'svelte';
import { quartOut } from 'svelte/easing';
import { Tween } from 'svelte/motion';
import { reducedMotionEnabled } from '../../motion';

const GROW_MS = 520;
/** How much of the time the last bar waits before it starts. */
const STAGGER = 0.35;

/** Every bar on its way from one height to the next, a little after the bar to its left. */
export function barsBetween(from: number[], to: number[]): (t: number) => number[] {
  // Another number of bars means another chart, so those grow from the baseline.
  const start = from.length === to.length ? from : to.map(() => 0);
  return (t) => to.map((height, i) => {
    const own = quartOut(Math.max(0, Math.min(1, t * (1 + STAGGER) - (STAGGER * i) / Math.max(1, to.length - 1))));
    return start[i] + (height - start[i]) * own;
  });
}

/** Heights that grow in, and move to their new value when the figures change. Call while a component is set up. */
export function growing(heights: () => number[]): { readonly current: number[] } {
  const still = typeof window === 'undefined' || reducedMotionEnabled();
  const first = untrack(heights);
  const tween = new Tween(still ? first : first.map(() => 0), { duration: GROW_MS, easing: (t) => t, interpolate: barsBetween });
  let last: number[] | null = null;
  $effect(() => {
    const next = heights();
    if (last && last.length === next.length && next.every((height, i) => height === last![i])) return;
    last = next;
    untrack(() => { void tween.set(next, reducedMotionEnabled() ? { duration: 0 } : undefined); });
  });
  return { get current() { return tween.current; } };
}

/**
 * A marker appears where the pointer is, and only from then on travels with it. True once it may travel.
 * Call while a component is set up.
 */
export function follows(shown: () => boolean): { readonly current: boolean } {
  let following = $state(false);
  $effect(() => {
    if (shown()) {
      if (untrack(() => following)) return;
      let frame = requestAnimationFrame(() => { frame = requestAnimationFrame(() => { following = true; }); });
      return () => cancelAnimationFrame(frame);
    }
    // Coming straight back while it still fades carries on from where it was.
    const timer = setTimeout(() => { following = false; }, 160);
    return () => clearTimeout(timer);
  });
  return { get current() { return following; } };
}
