import type { PillRest } from './engine';

type Invoke = (command: string, args?: Record<string, unknown>) => Promise<unknown>;

/**
 * Tells the native side where the capsule is and whether it takes clicks. Replies carry the state they
 * belong to, so a late one cannot open the next dictation's pill.
 */
export function createClickAreaReporter(invoke: Invoke, currentState: () => string) {
  type Rest = Pick<PillRest, 'rect' | 'interactive'>;
  let queue: Promise<void> = Promise.resolve();
  let newest = 0;
  let sent = '';

  function send(rest: Rest) {
    const expectedState = currentState();
    const key = JSON.stringify([rest.rect, rest.interactive, expectedState]);
    // Checked before taking a ticket: a repeat must not cancel the report it repeats.
    if (key === sent) return;
    sent = key;
    const ticket = ++newest;
    queue = queue.then(async () => {
      if (rest.rect.width) await invoke('set_pill_hit_rect', rest.rect);
      if (ticket === newest) await invoke('set_pill_interactive', { interactive: rest.interactive, expectedState });
    }).catch(() => { sent = ''; });
  }

  let latest: Rest | null = null;
  let pressed: Rest['rect'] | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;

  function report(rest: Rest) {
    latest = rest;
    send(pressed && rest.rect.width ? { rect: around(pressed, rest.rect), interactive: true } : rest);
  }
  /**
   * A button was pressed. The pill may shrink away from the pointer, so for the
   * length of a double click its old place still catches the second one.
   */
  report.press = () => {
    if (!latest?.rect.width) return;
    pressed = latest.rect;
    clearTimeout(timer);
    timer = setTimeout(() => {
      pressed = null;
      if (latest) send(latest);
    }, DOUBLE_CLICK_MS);
  };
  report.stop = () => clearTimeout(timer);
  return report;
}

const DOUBLE_CLICK_MS = 400;
function around(a: PillRest['rect'], b: PillRest['rect']): PillRest['rect'] {
  const x = Math.min(a.x, b.x);
  const y = Math.min(a.y, b.y);
  return { x, y, width: Math.max(a.x + a.width, b.x + b.width) - x, height: Math.max(a.y + a.height, b.y + b.height) - y };
}
