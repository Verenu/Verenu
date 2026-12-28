import type { PillRest } from './engine';

type Invoke = (command: string, args?: Record<string, unknown>) => Promise<unknown>;

/**
 * Tells the native side where the capsule is and whether it takes clicks. Replies carry the state they
 * belong to, so a late one cannot open the next dictation's pill.
 */
export function createClickAreaReporter(invoke: Invoke, currentState: () => string) {
  let queue: Promise<void> = Promise.resolve();
  let newest = 0;
  let sent = '';

  return (rest: Pick<PillRest, 'rect' | 'interactive'>) => {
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
  };
}
