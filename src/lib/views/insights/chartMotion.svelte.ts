import { untrack } from 'svelte';
import { quartOut } from 'svelte/easing';
import { Tween } from 'svelte/motion';
import { reducedMotionEnabled } from '../../motion';

const GROW_MS = 520;
const STAGGER = 0.35;

export function barsBetween(from: number[], to: number[]): (t: number) => number[] {
  const start = from.length === to.length ? from : to.map(() => 0);
  return (t) => to.map((height, i) => {
    const own = quartOut(Math.max(0, Math.min(1, t * (1 + STAGGER) - (STAGGER * i) / Math.max(1, to.length - 1))));
    return start[i] + (height - start[i]) * own;
  });
}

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

export function follows(shown: () => boolean): { readonly current: boolean } {
  let following = $state(false);
  $effect(() => {
    if (shown()) {
      if (untrack(() => following)) return;
      let frame = requestAnimationFrame(() => { frame = requestAnimationFrame(() => { following = true; }); });
      return () => cancelAnimationFrame(frame);
    }
    const timer = setTimeout(() => { following = false; }, 160);
    return () => clearTimeout(timer);
  });
  return { get current() { return following; } };
}
