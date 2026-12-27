// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';

vi.mock('./native', () => ({ haptic: () => {} }));

import { dragSheet, sheetOffset } from './sheet';

function touch(sheet: HTMLElement, type: string, y: number, at: number) {
  const event = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperties(event, { touches: { value: type === 'touchend' ? [] : [{ clientX: 100, clientY: y }] }, timeStamp: { value: at } });
  sheet.dispatchEvent(event);
}

describe('pulling a sheet', () => {
  afterEach(() => { vi.useRealTimers(); document.body.innerHTML = ''; });

  it('settles after a tap caught it on its way back', () => {
    vi.useFakeTimers();
    const sheet = document.createElement('div');
    Object.defineProperty(sheet, 'offsetHeight', { value: 600 });
    document.body.append(sheet);
    dragSheet(sheet);
    touch(sheet, 'touchstart', 100, 0);
    touch(sheet, 'touchmove', 110, 16);
    touch(sheet, 'touchmove', 220, 200);
    touch(sheet, 'touchend', 220, 400);
    vi.advanceTimersByTime(40);
    expect(sheetOffset(sheet)).toBeGreaterThan(20);

    touch(sheet, 'touchstart', 120, 450);
    touch(sheet, 'touchend', 120, 500);
    vi.advanceTimersByTime(2000);
    expect(sheetOffset(sheet)).toBe(0);
  });
});
