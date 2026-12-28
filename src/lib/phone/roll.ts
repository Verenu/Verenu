import { cubicOut } from 'svelte/easing';
import { reducedMotionEnabled } from '../motion';

const IN_MS = 380;
const OUT_MS = 260;
const ROOM_MS = 300;
const RISE_PX = 40;
const TURN_DEG = 62;
const BLUR_PX = 5;

/** One face of the roller. 0 faces the reader, -1 has rolled off the top, 1 waits below. */
function face(at: number): string {
  const far = Math.abs(at);
  return `transform: perspective(360px) translateY(${(at * RISE_PX).toFixed(2)}px) rotateX(${(-at * TURN_DEG).toFixed(2)}deg); opacity: ${(1 - far).toFixed(3)}; filter: blur(${(far * BLUR_PX).toFixed(2)}px)`;
}

/** Where a face is right now, so a second tap takes over from there and nothing jumps. */
function placeOf(node: Element): number {
  const { opacity, transform } = getComputedStyle(node);
  const far = 1 - Number(opacity || 1);
  return far && new DOMMatrix(transform).m42 < 0 ? -far : far;
}

export interface RollParams {
  /** 1 rolls up to the next one, -1 rolls back down. */
  direction: 1 | -1;
}

export function rollIn(_node: Element, { direction }: RollParams) {
  if (reducedMotionEnabled()) return { duration: 100, css: (t: number) => `opacity: ${t}` };
  return { duration: IN_MS, easing: cubicOut, css: (t: number) => face(direction * (1 - t)) };
}

export function rollOut(node: Element, { direction }: RollParams) {
  if (reducedMotionEnabled()) return { duration: 80, css: (t: number) => `opacity: ${t}` };
  const from = placeOf(node);
  return { duration: OUT_MS, easing: cubicOut, css: (t: number) => face(-direction + (from + direction) * t) };
}

/** Back slides in from the left edge and pushes the control beside it over. That control resizes, so its text never stretches. */
export function makeRoom(_node: Element) {
  if (reducedMotionEnabled()) return { duration: 100, css: (t: number) => `opacity: ${t}` };
  return { duration: ROOM_MS, easing: cubicOut, css: (t: number) => `width: ${(t * 48).toFixed(2)}px; margin-right: ${(t * 6).toFixed(2)}px; opacity: ${t.toFixed(3)}` };
}

/** One control becomes another in the same place. The blur keeps the two labels from reading as one. */
export function swap(_node: Element) {
  if (reducedMotionEnabled()) return { duration: 100, css: (t: number) => `opacity: ${t}` };
  return { duration: 220, css: (t: number) => `opacity: ${t.toFixed(3)}; filter: blur(${((1 - t) * BLUR_PX).toFixed(2)}px)` };
}
