import { cubicIn, cubicOut } from 'svelte/easing';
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

export const NAV_ORDER = ['home', 'insights', 'dictionary', 'snippets', 'style'] as const;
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

export function motionPx(px: number): number {
  return reducedMotionEnabled() ? Math.max(2, Math.round(px * 0.5)) : px;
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

export function drawerSlide(node: Element, params: MotionTransitionParams = {}, options: TransitionOptions = {}) {
  if (sheets) return sheetSlide(node as HTMLElement, options);
  const duration = motionMs(params.duration ?? MOTION_MS.panel);
  const width = node.getBoundingClientRect().width || 480;
  const distance = params.distance ?? (reducedMotionEnabled() ? motionPx(MOTION_PX.panel) : width);
  return {
    duration,
    easing: cubicOut,
    css: (t: number) => {
      const x = (1 - t) * distance;
      return `opacity:${reducedMotionEnabled() ? t : 0.4 + t * 0.6}; -webkit-transform: translate3d(${x}px, 0, 0); transform: translate3d(${x}px, 0, 0);`;
    },
  };
}

export function modalCard(node: Element, params: MotionTransitionParams = {}, options: TransitionOptions = {}) {
  if (sheets) return sheetSlide(node as HTMLElement, options);
  const duration = motionMs(params.duration ?? 220);
  const distance = params.distance ?? motionPx(MOTION_PX.panel);
  const scaleFrom = params.scaleFrom ?? 0.97;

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
      return `opacity:${0.001 + t * 0.999}; -webkit-transform: translate3d(${x}px, ${y}px, 0); transform: translate3d(${x}px, ${y}px, 0);`;
    },
  };
}

/** Scale and fade a popover from its top-right corner, like it grows out of its trigger. */
export function popoverPop(_node: Element, params: MotionTransitionParams & { origin?: string } = {}) {
  const duration = motionMs(params.duration ?? MOTION_MS.fast);
  const distance = params.distance ?? motionPx(MOTION_PX.nudge) * 0.6;
  const scaleFrom = params.scaleFrom ?? 0.94;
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

export function listItemCollapse(node: HTMLElement, params: MotionTransitionParams = {}) {
  const duration = motionMs(params.duration ?? 200);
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
  const scaleFrom = 0.18;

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
