import { cubicIn, cubicOut, quartOut } from 'svelte/easing';
import { dragSheet, sheetOffset } from './phone/sheet';

export { SETTINGS_SECTION_ORDER } from './settingsSections';

export const MOTION_MS = {
  fast: 140,
  base: 200,
  panel: 260,
  page: 220,
} as const;

export const MOTION_PX = {
  nudge: 6,
  lift: 8,
  panel: 12,
  page: 8,
} as const;

/** Top to bottom, as the rail lists them. */
export const NAV_ORDER = ['home', 'insights', 'dictionary', 'snippets', 'style', 'contexts'] as const;
export const STYLE_TAB_ORDER = ['cleanup', 'personal', 'apps'] as const;

export function directionFromOrder(current: string, next: string, order: readonly string[]): 1 | -1 {
  const oldIdx = order.indexOf(current);
  const newIdx = order.indexOf(next);
  if (oldIdx === -1 || newIdx === -1 || oldIdx === newIdx) return 1;
  return newIdx > oldIdx ? 1 : -1;
}

export function reducedMotionEnabled(): boolean {
  return typeof window !== 'undefined' && window.matchMedia?.('(prefers-reduced-motion: reduce)').matches === true;
}

export function motionMs(ms: number): number {
  return reducedMotionEnabled() ? Math.max(80, Math.round(ms * 0.6)) : ms;
}

/** Under reduced motion nothing travels, so only the fade is left. */
export function motionPx(px: number): number {
  return reducedMotionEnabled() ? 0 : px;
}

/** Set by the phone layout, where every popup is a sheet that comes up from the bottom. */
let sheets = false;
export function setSheetMotion(on: boolean): void { sheets = on; }

const SHEET_IN_MS = 380;
const SHEET_OUT_MS = 240;
/** Settles like the spring the sheet uses under a finger. */
const sheetIn = (t: number) => 1 - Math.pow(1 - t, 4);

function sheetSlide(node: HTMLElement, options?: TransitionOptions) {
  dragSheet(node);
  if (reducedMotionEnabled()) return { duration: 120, css: (t: number) => `opacity:${t};` };
  const height = Math.max(1, node.offsetHeight + 24);
  if (options?.direction !== 'out') return { duration: SHEET_IN_MS, easing: sheetIn, css: (t: number) => `transform: translate3d(0, ${(1 - t) * height}px, 0);` };
  // A sheet that was pulled down leaves from where the finger let go.
  const from = sheetOffset(node);
  return { duration: Math.max(120, SHEET_OUT_MS * (1 - from / height)), easing: cubicOut, css: (t: number) => `transform: translate3d(0, ${from + (height - from) * (1 - t)}px, 0);` };
}

export interface MotionTransitionParams {
  duration?: number;
  /** Already scaled for reduced motion. */
  delay?: number;
  distance?: number;
  axis?: 'x' | 'y';
  scaleFrom?: number;
}

interface TransitionOptions {
  direction?: 'in' | 'out' | 'both';
}

export function modalBackdrop(_node: Element, params: MotionTransitionParams = {}) {
  const duration = motionMs(sheets ? 260 : params.duration ?? 180);
  return {
    duration,
    easing: cubicOut,
    css: (t: number) => `opacity:${t};`,
  };
}

export function modalCard(node: Element, params: MotionTransitionParams = {}, options: TransitionOptions = {}) {
  if (sheets) return sheetSlide(node as HTMLElement, options);
  const duration = motionMs(params.duration ?? 220);
  const distance = params.distance ?? motionPx(MOTION_PX.panel);
  const scaleFrom = reducedMotionEnabled() ? 1 : params.scaleFrom ?? 0.97;

  return {
    duration,
    easing: cubicOut,
    css: (t: number) => {
      const u = 1 - t;
      const scale = scaleFrom + (1 - scaleFrom) * t;
      return `opacity:${t}; -webkit-transform: translate3d(0, ${u * distance}px, 0) scale(${scale}); transform: translate3d(0, ${u * distance}px, 0) scale(${scale});`;
    },
  };
}

/**
 * Slide and fade a panel in or out. Inert state is applied once when the
 * transition starts, not on every frame. Callers that can reverse a swap
 * mid-flight (the page wrappers in App.svelte) set that state themselves.
 *
 * Swapped panels overlap while both are translucent. An outro runs with an
 * ease-in so the leaving panel stays opaque while the entering one rises;
 * easing both out lets the background show through mid-swap and reads as a
 * flicker.
 */
export function pageSwap(node: HTMLElement, params: MotionTransitionParams = {}, options: TransitionOptions = {}) {
  const duration = motionMs(params.duration ?? 260);
  const axis = params.axis ?? 'y';
  const distance = params.distance ?? motionPx(MOTION_PX.page);
  const isOutro = options.direction === 'out';
  // Something that takes a place at once is readable from its first frame. Only one that waits for the old one starts from nothing.
  const start = isOutro || params.delay ? 0.001 : 0.5;

  node.inert = isOutro;
  if (isOutro) node.setAttribute('aria-hidden', 'true');
  else node.removeAttribute('aria-hidden');
  node.style.pointerEvents = isOutro ? 'none' : '';

  return {
    duration,
    delay: params.delay ?? 0,
    easing: isOutro ? cubicIn : cubicOut,
    css: (t: number) => {
      const u = 1 - t;
      const x = axis === 'x' ? u * distance : 0;
      const y = axis === 'y' ? u * distance : 0;
      return `opacity:${start + t * (1 - start)}; -webkit-transform: translate3d(${x}px, ${y}px, 0); transform: translate3d(${x}px, ${y}px, 0);`;
    },
  };
}

/** The old page is gone from the first frame. Taking it apart waits a moment, so that work never lands in the new page's first frames. */
export function pageGone(node: HTMLElement) {
  node.inert = true;
  node.setAttribute('aria-hidden', 'true');
  // Svelte applies `css` only from the next frame, and an entrance that is still running
  // outranks these styles. Without both steps the old page would count as shown until then.
  for (const animation of node.getAnimations?.() ?? []) animation.cancel();
  const hidden = { opacity: '0', visibility: 'hidden' };
  Object.assign(node.style, hidden);
  return {
    duration: MOTION_MS.base,
    css: () => 'opacity:0; visibility:hidden; pointer-events:none;',
    // Svelte also calls this when the page is wanted back before it was taken apart.
    tick: (t: number) => { if (t === 1) for (const name of Object.keys(hidden)) node.style.removeProperty(name); },
  };
}

/** Scale and fade a popover from its top-right corner, like it grows out of its trigger. */
export function popoverPop(_node: Element, params: MotionTransitionParams & { origin?: string } = {}) {
  const duration = motionMs(params.duration ?? MOTION_MS.fast);
  const distance = params.distance ?? motionPx(MOTION_PX.nudge) * 0.6;
  const scaleFrom = reducedMotionEnabled() ? 1 : params.scaleFrom ?? 0.94;
  const origin = params.origin ?? 'top right';
  return {
    duration,
    easing: cubicOut,
    css: (t: number) => {
      const u = 1 - t;
      const scale = scaleFrom + (1 - scaleFrom) * t;
      return `opacity:${t}; transform-origin:${origin}; transform: translate3d(0, ${-u * distance}px, 0) scale(${scale});`;
    },
  };
}

/**
 * A menu unrolls from the edge that touches its button and rolls back into it. `.open-above` menus unroll upward.
 * Only the shell moves here. The first rows follow it in CSS (`menu-row` in ui.css).
 */
export function menuPop(node: Element, _params: object = {}, options: TransitionOptions = {}) {
  const out = options.direction === 'out';
  const duration = motionMs(out ? 110 : MOTION_MS.base);
  if (reducedMotionEnabled()) return { duration, css: (t: number) => `opacity:${t};` };
  return () => {
    // Read after actions ran, so a menu that opens upward is already marked.
    const up = node.classList.contains('open-above');
    return {
      duration,
      easing: out ? cubicIn : quartOut,
      css: (t: number, u: number) =>
        `opacity:${Math.min(1, t * 1.6)}; transform-origin: ${up ? 'bottom' : 'top'}; transform: translate3d(0, ${(up ? 6 : -6) * u}px, 0) scale(${1 - 0.02 * u}, ${1 - 0.1 * u});`,
    };
  };
}

/** Opens a section by making room for it, then bringing its content in from under the row that opened it. `duration` is already scaled for reduced motion. */
export function unfold(node: HTMLElement, params: { duration?: number } = {}) {
  const style = getComputedStyle(node);
  const sizes = (['height', 'paddingTop', 'paddingBottom', 'marginTop', 'marginBottom', 'borderTopWidth', 'borderBottomWidth'] as const)
    .map((name) => [name.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`), parseFloat(style[name]) || 0] as const)
    .filter(([, value]) => value !== 0);
  const still = reducedMotionEnabled();
  return {
    duration: params.duration ?? motionMs(MOTION_MS.panel),
    easing: quartOut,
    css: (t: number) =>
      `overflow:hidden; opacity:${still ? t : Math.max(0, (t - 0.25) / 0.75)}; ${still ? '' : sizes.map(([name, value]) => `${name}:${value * t}px`).join(';')}`,
  };
}

/** Comes in from under the bottom edge of the window and leaves the same way. */
export function noticeSlide(node: HTMLElement) {
  // On a phone the notice sits above the bottom bar, so it only lifts into place.
  const distance = sheets ? MOTION_PX.nudge : node.offsetHeight + 28;
  const still = reducedMotionEnabled();
  return {
    duration: motionMs(MOTION_MS.panel),
    easing: quartOut,
    css: (t: number, u: number) => `opacity:${still || sheets ? t : Math.min(1, t * 3)}; ${still ? '' : `transform: translate3d(0, ${u * distance}px, 0);`}`,
  };
}

/** Brings something in from the place that had it before. Text keeps its size, lined up on its right edge. */
export function slideFrom(node: HTMLElement, from: DOMRect, { resize = true } = {}): void {
  const to = node.getBoundingClientRect();
  if (!from.width || !to.width || reducedMotionEnabled()) return;
  const [dx, dy] = [resize ? from.left - to.left : from.right - to.right, from.top - to.top];
  if (!dx && !dy) return;
  if (resize) node.style.transformOrigin = '0 0';
  const start = `translate3d(${dx}px, ${dy}px, 0)${resize ? ` scale(${from.width / to.width}, ${from.height / to.height})` : ''}`;
  node.animate([{ transform: start }, { transform: 'none' }], { duration: MOTION_MS.panel, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' });
}

type Mark = { node: HTMLElement; rect: DOMRect; left: number };
const marks = new Map<string, Mark>();

/**
 * The highlight of a chosen item slides over from the item that had it, across separate lists too.
 * Each chosen item draws its own highlight, and highlights with the same name take over from each other.
 */
export function travel(node: HTMLElement, name: string) {
  const previous = marks.get(name);
  const from = previous?.node.isConnected && previous.node !== node ? previous.node.getBoundingClientRect()
    : previous && performance.now() - previous.left < 120 ? previous.rect : null;
  const to = node.getBoundingClientRect();
  marks.set(name, { node, rect: to, left: Infinity });
  if (from) slideFrom(node, from);
  return {
    destroy() {
      const mark = marks.get(name);
      // Svelte may have taken it out of the page already, where it measures as nothing.
      if (mark?.node === node) marks.set(name, { node, rect: node.isConnected ? node.getBoundingClientRect() : mark.rect, left: performance.now() });
    },
  };
}

export function listItemCollapse(node: HTMLElement, params: MotionTransitionParams = {}) {
  const duration = motionMs(params.duration ?? 200);
  if (reducedMotionEnabled()) return { duration, css: (t: number) => `opacity: ${t};` };
  const style = getComputedStyle(node);
  const height = node.offsetHeight;
  const paddingTop = parseFloat(style.paddingTop) || 0;
  const paddingBottom = parseFloat(style.paddingBottom) || 0;
  const marginTop = parseFloat(style.marginTop) || 0;
  const marginBottom = parseFloat(style.marginBottom) || 0;
  const borderTopWidth = parseFloat(style.borderTopWidth) || 0;
  const borderBottomWidth = parseFloat(style.borderBottomWidth) || 0;

  return {
    duration,
    easing: cubicOut,
    css: (t: number) => `
      overflow: hidden;
      opacity: ${t};
      height: ${Math.max(0, height * t)}px;
      padding-top: ${paddingTop * t}px;
      padding-bottom: ${paddingBottom * t}px;
      margin-top: ${marginTop * t}px;
      margin-bottom: ${marginBottom * t}px;
      border-top-width: ${borderTopWidth * t}px;
      border-bottom-width: ${borderBottomWidth * t}px;
    `,
  };
}

export interface ExpandFromOriginParams {
  origin?: { x: number; y: number };
  duration?: number;
}

export function expandFromOrigin(node: Element, params: ExpandFromOriginParams = {}, options?: TransitionOptions) {
  if (sheets) return sheetSlide(node as HTMLElement, options);
  const duration = motionMs(params.duration ?? 240);
  const nodeRect = node.getBoundingClientRect();
  const originX = params.origin ? params.origin.x - nodeRect.left : nodeRect.width / 2;
  const originY = params.origin ? params.origin.y - nodeRect.top : nodeRect.height / 2;
  const scaleFrom = reducedMotionEnabled() ? 1 : 0.18;

  return {
    duration,
    easing: cubicOut,
    css: (t: number) => {
      const scale = scaleFrom + (1 - scaleFrom) * t;
      return `opacity:${t}; -webkit-transform: scale(${scale}); transform: scale(${scale}); transform-origin: ${originX}px ${originY}px;`;
    },
  };
}

export interface AnimateWidthParams {
  text: string;
  min?: number;
  max?: number;
}

export function animateWidth(node: HTMLElement, params: AnimateWidthParams = { text: '' }) {
  const transition = () =>
    `width ${motionMs(MOTION_MS.base)}ms cubic-bezier(0.22, 1, 0.36, 1)`;

  function applyWidth(animate: boolean) {
    const { min = 0, max = Infinity } = params;
    const prevWidth = node.style.width;

    node.style.transition = 'none';
    node.style.width = 'max-content';
    const natural = node.getBoundingClientRect().width;
    const target = Math.max(min, Math.min(Math.ceil(natural), max));

    if (animate && prevWidth) {
      node.style.width = prevWidth;
      void node.offsetWidth;
      node.style.transition = transition();
      node.style.width = `${target}px`;
    } else {
      node.style.width = `${target}px`;
      void node.offsetWidth;
      node.style.transition = transition();
    }
  }

  let rafId = 0;
  let domListener: (() => void) | null = null;

  if (document.readyState === 'loading') {
    domListener = () => { rafId = requestAnimationFrame(() => applyWidth(false)); };
    document.addEventListener('DOMContentLoaded', domListener, { once: true });
  } else {
    rafId = requestAnimationFrame(() => applyWidth(false));
  }

  return {
    update(newParams: AnimateWidthParams) {
      params = newParams;
      cancelAnimationFrame(rafId);
      rafId = requestAnimationFrame(() => applyWidth(true));
    },
    destroy() {
      cancelAnimationFrame(rafId);
      if (domListener) document.removeEventListener('DOMContentLoaded', domListener);
    },
  };
}
