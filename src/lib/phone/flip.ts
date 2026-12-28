import { tick } from 'svelte';
import { reducedMotionEnabled } from '../motion';

const AHEAD_PX = 700;

/** Changes a list and lets everything that moved slide to its new place, instead of jumping. */
export async function flip(root: HTMLElement | null, selector: string, change: () => void): Promise<void> {
  if (!root || reducedMotionEnabled()) {
    change();
    await tick();
    return;
  }
  const before = new Map<Element, number>();
  for (const node of root.querySelectorAll(selector)) {
    const { top, bottom } = node.getBoundingClientRect();
    if (bottom > -200 && top < innerHeight + AHEAD_PX) before.set(node, top);
  }
  change();
  await tick();
  for (const [node, top] of before) {
    if (!node.isConnected) continue;
    const moved = top - node.getBoundingClientRect().top;
    if (Math.abs(moved) < 1) continue;
    node.animate([{ transform: `translateY(${moved}px)` }, { transform: 'none' }], { duration: 320, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' });
  }
}
