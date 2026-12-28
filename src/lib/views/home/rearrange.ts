import { MOTION_MS } from '../../motion';

/** Newest first: a time, and the id for entries of the same second. */
export type Order = readonly [time: number, id: number];

/** Where a row is in the window, and where it belongs among all rows, also those of another filter. */
export type Box = { key: string; top: number; height: number; order: Order };

/**
 * `glide` rows are in both lists, or come in from past the end of the old one. `unfold` rows are new between two others,
 * `fold` rows are gone, and `leave` rows are still in the list but pushed out of the window.
 */
export type Move = { key: string; kind: 'glide' | 'unfold' | 'fold' | 'leave'; from: number; to: number; height: number; fade?: boolean };

/**
 * Works out how one list turns into another. Every row moves along the same curve from its old place to its new one, and a
 * row that comes or goes has no height at that end. The rows of both lists keep one order, so they never cross, not even
 * when the next filter takes over halfway.
 *
 * @param before The rows on screen, in any order.
 * @param after The rows drawn now.
 * @param listed Whether a row that is not drawn is still in the list.
 */
export function planMoves(before: readonly Box[], after: readonly Box[], listed: (key: string) => boolean): Move[] {
  const old = new Map(before.map((box) => [box.key, box]));
  const drawn = new Map(after.map((box) => [box.key, box]));
  const all = [...after, ...before.filter((box) => !drawn.has(box.key))]
    .sort((a, b) => b.order[0] - a.order[0] || b.order[1] - a.order[1]);

  // Where each row starts. A new one opens right above the next row that was there, or follows the old list up in one piece.
  const from = new Map<string, number>();
  let last = -1;
  all.forEach((box, index) => { if (old.has(box.key)) last = index; });
  let next = 0;
  for (let index = last; index >= 0; index -= 1) {
    next = old.get(all[index].key)?.top ?? next;
    from.set(all[index].key, next);
  }
  const bottom = last < 0 ? undefined : old.get(all[last].key);
  let start = bottom ? bottom.top + bottom.height : (after[0]?.top ?? 0) + 10;
  for (const box of all.slice(last + 1)) {
    from.set(box.key, start);
    start += box.height;
  }

  // Where each row ends. One that is gone folds away right under the row above it. One that is listed but not drawn is
  // further down than anything on screen.
  let end = Math.min(...[...after, ...(after.length ? [] : before)].map((box) => box.top));
  return all.map((box, index) => {
    const place = drawn.get(box.key);
    const move = { key: box.key, from: from.get(box.key)!, to: place?.top ?? end, height: box.height };
    if (!place && !listed(box.key)) return { ...move, kind: 'fold' };
    end = move.to + box.height;
    if (!place) return { ...move, kind: 'leave' };
    if (index > last) return { ...move, kind: 'glide', fade: true };
    return { ...move, kind: old.has(box.key) ? 'glide' : 'unfold' };
  });
}

/** How much of a row shows while it is on its way in or out. */
export type Look = { clipPath: string; opacity: string };

const DURATION = MOTION_MS.panel + 140;
/** Slower to start than the usual curve. The fold is the message, so it has to be seen. */
const EASING = 'cubic-bezier(0.4, 0.1, 0.1, 1)';
const OPEN = 'inset(0 -10px 0% -10px)';
const SHUT = 'inset(0 -10px 100% -10px)';

/** What a row that is still moving looks like right now, or nothing when all of it shows. */
export function lookOf(row: Element): Look | null {
  if (!row.getAnimations().length) return null;
  const { clipPath, opacity } = getComputedStyle(row);
  return clipPath === 'none' && opacity === '1' ? null : { clipPath: clipPath === 'none' ? OPEN : clipPath, opacity };
}

/**
 * Plays the moves on `body`, the element around the list. Calls `onend` once they are over. `looks` are rows that were
 * caught in the middle of an earlier move. They go on from there.
 *
 * @returns `end` ends them at once. `join` is for a row that is only drawn now, because someone scrolls meanwhile. It
 * moves along with the row above it. When the list is opening up instead, scrolling that far ends the moves.
 */
export function playMoves(body: HTMLElement, moves: readonly Move[], rows: Map<string, HTMLElement>, looks: ReadonlyMap<string, Look>, onend: () => void): { end: () => void; join: (row: HTMLElement) => void } {
  const bodyTop = body.getBoundingClientRect().top;
  const layer = document.createElement('div');
  layer.className = 'leaving-rows';
  layer.setAttribute('aria-hidden', 'true');
  layer.inert = true;
  const running: Animation[] = [];
  const pushing = moves.some((move) => move.kind === 'leave');
  /** How far each row starts from where it ends. */
  const shifts = new WeakMap<Element, number>();
  for (const { key, kind, from, to, height, fade } of moves) {
    const row = rows.get(key);
    if (!row) continue;
    const gone = kind === 'fold' || kind === 'leave';
    const look = looks.get(key);
    let node = row;
    if (gone) {
      node = row.cloneNode(true) as HTMLElement;
      node.style.cssText = `position:absolute; inset:${from - bodyTop}px 0 auto; height:${height}px;`;
      node.dataset.key = key;
      layer.append(node);
    } else shifts.set(row, from - to);
    if (!gone && from === to && kind === 'glide' && !fade && !look) continue;
    const start: Keyframe = { transform: `translateY(${gone ? 0 : from - to}px)` };
    const end: Keyframe = { transform: `translateY(${gone ? to - from : 0}px)` };
    if (kind === 'fold' || kind === 'unfold' || look) {
      start.clipPath = look?.clipPath ?? (kind === 'unfold' ? SHUT : OPEN);
      end.clipPath = kind === 'fold' ? SHUT : OPEN;
    }
    if (kind === 'fold' || kind === 'unfold' || fade || look) {
      start.opacity = look?.opacity ?? (kind === 'fold' ? 1 : 0);
      end.opacity = kind === 'fold' ? 0 : 1;
    }
    running.push(node.animate([start, end], { duration: DURATION, easing: EASING, fill: gone ? 'forwards' : 'none' }));
  }
  if (layer.childElementCount) body.append(layer);

  const join = (row: HTMLElement) => {
    const { currentTime } = running[0] ?? {};
    if (over || currentTime == null) return;
    // Rows that were being pushed out are about to be seen a second time.
    // Only known once the rest of the list is drawn.
    if (pushing) return queueMicrotask(() => { if (row.getBoundingClientRect().top < window.innerHeight) finish(); });
    const shift = shifts.get(row.previousElementSibling ?? row) ?? 0;
    shifts.set(row, shift);
    const animation = row.animate([{ transform: `translateY(${shift}px)` }, { transform: 'none' }], { duration: DURATION, easing: EASING });
    animation.currentTime = currentTime;
    running.push(animation);
  };

  let over = false;
  const finish = () => {
    if (over) return;
    over = true;
    for (const animation of running) animation.cancel();
    layer.remove();
    onend();
  };
  void Promise.allSettled(running.map((animation) => animation.finished)).then(finish);
  return { end: finish, join };
}
