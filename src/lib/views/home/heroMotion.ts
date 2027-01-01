import { quartOut } from 'svelte/easing';
import { MOTION_MS, motionMs, reducedMotionEnabled } from '../../motion';

/** How tall the last card was. The banner starts out as tall and settles into its own height. */
let from = 0;

/** A card comes in, or back while it was still leaving, such as after a quick Undo. */
export function come(node: HTMLElement) {
  node.inert = false;
  node.classList.remove('leaving');
  return { duration: motionMs(MOTION_MS.base), css: (t: number) => `opacity:${t}` };
}

/** What the card says goes first. Then its surface clears, in the same shape as the banner underneath. */
export function clear(node: HTMLElement) {
  from = node.offsetHeight;
  let again = false;
  // Svelte keeps what this returns for a card that came back, and calls the inner part each time it leaves.
  return () => {
    if (again) from = node.offsetHeight;
    again = true;
    node.inert = true;
    node.classList.add('leaving');
    return { duration: motionMs(300), css: (t: number) => `opacity:${Math.min(1, t * 1.6)}` };
  };
}

/** The card's shape turns dark and closes around the shortcut. */
export function settle(node: HTMLElement) {
  const to = node.offsetHeight;
  const start = from;
  from = 0;
  if (!start || reducedMotionEnabled()) return { duration: motionMs(MOTION_MS.base), css: (t: number) => `opacity:${t}` };
  node.classList.add('settling');
  return { duration: 520, easing: quartOut, css: (t: number) => `height:${start + (to - start) * t}px` };
}
