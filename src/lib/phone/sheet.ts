import { spring, type Spring } from './spring';
import { haptic } from './native';

const SLOP = 7;
const FLICK = 0.5;

const attached = new WeakSet<HTMLElement>();
const offsets = new WeakMap<HTMLElement, number>();

/** Where a finger left the sheet, so its exit starts from there. */
export const sheetOffset = (node: Element): number => offsets.get(node as HTMLElement) ?? 0;

function scrolledInside(target: Element, sheet: HTMLElement): boolean {
  for (let node: Element | null = target; node && node !== sheet; node = node.parentElement) {
    if (node.scrollTop > 0 && node.scrollHeight > node.clientHeight + 1) return true;
  }
  return false;
}

/**
 * Lets a sheet be pulled down by its handle, its title, or its content once that is scrolled to the top.
 * Closing goes through Escape, so a sheet that is saving can still refuse, and then it springs back.
 */
export function dragSheet(sheet: HTMLElement): void {
  if (attached.has(sheet)) return;
  attached.add(sheet);

  let startX = 0;
  let startY = 0;
  let y = 0;
  let dragging = false;
  let watching = false;
  let lastY = 0;
  let lastAt = 0;
  let speed = 0;
  let settle: Spring | null = null;

  const move = (next: number) => {
    y = Math.max(0, next);
    offsets.set(sheet, y);
    sheet.style.transform = y ? `translate3d(0, ${y}px, 0)` : '';
  };

  sheet.addEventListener('touchstart', (event) => {
    if (event.touches.length !== 1 || sheet.inert) { watching = false; return; }
    const target = event.target as Element;
    watching = !target.closest('input[type="range"], [data-no-swipe]') && !scrolledInside(target, sheet);
    if (settle && y > 0) { settle.stop(); settle = null; }
    startX = event.touches[0].clientX;
    startY = event.touches[0].clientY - y;
    dragging = false;
    speed = 0;
    lastY = event.touches[0].clientY;
    lastAt = event.timeStamp;
  }, { passive: true });

  // Not passive: once the sheet moves, the page under the finger must not scroll as well.
  sheet.addEventListener('touchmove', (event) => {
    if (!watching) return;
    const touch = event.touches[0];
    const dy = touch.clientY - startY;
    if (!dragging) {
      const dx = Math.abs(touch.clientX - startX);
      if (dy < -SLOP || dx > SLOP + 3) { watching = false; return; }
      if (dy < SLOP) return;
      // Text that is being selected or a field that scrolls keeps the finger.
      const target = event.target as Element;
      if (target.closest('textarea, input') && !target.closest('.ui-modal-head')) { watching = false; return; }
      dragging = true;
      startY += SLOP;
    }
    event.preventDefault();
    const gap = Math.max(1, event.timeStamp - lastAt);
    speed = 0.6 * ((touch.clientY - lastY) / gap) + 0.4 * speed;
    lastY = touch.clientY;
    lastAt = event.timeStamp;
    move(touch.clientY - startY);
  }, { passive: false });

  const end = (event: TouchEvent) => {
    if (!dragging) {
      // The finger caught a sheet that was still springing back, and then let go without pulling.
      if (y > 0 && !settle && !sheet.inert) release(0);
      return;
    }
    dragging = false;
    watching = false;
    if (event.timeStamp - lastAt > 90) speed = 0;
    const height = sheet.offsetHeight || 1;
    if (event.type !== 'touchcancel' && (speed > FLICK || (y > height * 0.38 && speed > -0.2))) {
      haptic('light');
      sheet.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
      // A sheet that is still here two frames later chose to stay.
      requestAnimationFrame(() => requestAnimationFrame(() => {
        if (sheet.isConnected && !sheet.inert && y > 0) release(0);
      }));
      return;
    }
    release(speed * 1000);
  };
  const release = (velocity: number) => {
    settle = spring(y, 0, velocity, move, () => { settle = null; });
  };
  sheet.addEventListener('touchend', end);
  sheet.addEventListener('touchcancel', end);
}

