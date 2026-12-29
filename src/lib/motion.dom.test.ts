import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { fitMenu } from './menuFit';
import { expandFromOrigin, modalCard, motionPx, pageGone, pageSwap, popoverPop, travel } from './motion';

const box = (x: number, y: number, width = 100, height = 30) => ({ x, y, left: x, top: y, width, height }) as DOMRect;
const animate = vi.fn();

function item(rect: DOMRect): HTMLElement {
  const node = document.createElement('i');
  document.body.append(node);
  node.getBoundingClientRect = () => (node.isConnected ? rect : box(0, 0, 0, 0));
  node.animate = animate;
  return node;
}

beforeEach(() => animate.mockReset());
afterEach(() => { document.body.replaceChildren(); vi.unstubAllGlobals(); });

it('slides from the item that had the highlight, even after that one left the page', () => {
  const first = item(box(10, 20));
  const held = travel(first, 'removed');
  expect(animate).not.toHaveBeenCalled();
  first.remove();
  held.destroy();
  travel(item(box(10, 80, 50)), 'removed');
  expect(animate.mock.calls[0][0][0]).toEqual({ transform: 'translate3d(0px, -60px, 0) scale(2, 1)' });
});

it('stays still for reduced motion', () => {
  vi.stubGlobal('matchMedia', () => ({ matches: true }));
  travel(item(box(10, 20)), 'reduced');
  travel(item(box(10, 80)), 'reduced');
  expect(animate).not.toHaveBeenCalled();
});

it('shows a page from its first frame, and hides the one it replaces', () => {
  const shown = (params: { delay?: number }) => Number(/opacity:([\d.]+)/.exec(pageSwap(item(box(0, 0)), params).css(0))?.[1]);
  expect(shown({})).toBeGreaterThanOrEqual(0.5);
  expect(shown({ delay: 60 })).toBeLessThan(0.01);
  const old = item(box(0, 0));
  const gone = pageGone(old);
  expect(gone.css()).toContain('opacity:0; visibility:hidden');
  expect(old.inert).toBe(true);
  expect([old.style.opacity, old.style.visibility]).toEqual(['0', 'hidden']);
  gone.tick(1);
  expect([old.style.opacity, old.style.visibility]).toEqual(['', '']);
});

it('only fades under reduced motion', () => {
  vi.stubGlobal('matchMedia', () => ({ matches: true }));
  expect(motionPx(12)).toBe(0);
  for (const transition of [modalCard, popoverPop, expandFromOrigin]) expect(transition(item(box(0, 0))).css(0.5)).toMatch(/scale\(1\)/);
});

it('keeps a menu inside the page, and fits it again when the window changes', () => {
  for (const el of [document.documentElement, document.body]) el.style.overflowY = 'visible';
  const page = item(box(0, 0));
  page.style.overflowY = 'auto';
  let bottom = 600;
  page.getBoundingClientRect = () => ({ top: 0, bottom }) as DOMRect;
  const wrapper = document.createElement('div');
  const menu = document.createElement('div');
  page.append(wrapper);
  wrapper.append(menu);
  wrapper.getBoundingClientRect = () => ({ top: 300, bottom: 330 }) as DOMRect;
  Object.defineProperty(menu, 'scrollHeight', { value: 240 });
  const fitted = fitMenu(menu);
  expect(menu.classList.contains('open-above')).toBe(false);
  expect(menu.style.maxHeight).toBe('258px');
  bottom = 400;
  window.dispatchEvent(new Event('resize'));
  expect(menu.classList.contains('open-above')).toBe(true);
  expect(menu.style.maxHeight).toBe('288px');
  fitted.destroy();
  bottom = 600;
  window.dispatchEvent(new Event('resize'));
  expect(menu.classList.contains('open-above')).toBe(true);
});
