import { quartOut } from 'svelte/easing';
import { MOTION_MS, motionMs, reducedMotionEnabled } from '../../motion';

let from = 0;

export function come(node: HTMLElement) {
  node.inert = false;
  node.classList.remove('leaving');
  return { duration: motionMs(MOTION_MS.base), css: (t: number) => `opacity:${t}` };
}

export function clear(node: HTMLElement) {
  from = node.offsetHeight;
  // Svelte keeps what this returns for a card that came back, and calls the inner part each time it leaves.
  return () => {
    node.inert = true;
    node.classList.add('leaving');
    return { duration: motionMs(300), css: (t: number) => `opacity:${Math.min(1, t * 1.6)}` };
  };
}

export function settle(node: HTMLElement) {
  const to = node.offsetHeight;
  const start = from;
  from = 0;
  if (!start || reducedMotionEnabled()) return { duration: motionMs(MOTION_MS.base), css: (t: number) => `opacity:${t}` };
  node.classList.add('settling');
  return { duration: 520, easing: quartOut, css: (t: number) => `height:${start + (to - start) * t}px` };
}
