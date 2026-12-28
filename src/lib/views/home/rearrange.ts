import { MOTION_MS } from '../../motion';

/** Where a row is in the window. */
export type Box = { key: string; top: number; height: number };

/**
 * `glide` rows are in both lists, or come in from past the end of the old one. `unfold` rows are new between two others,
 * `fold` rows are gone, and `leave` rows are still in the list but pushed out of the window.
 */
export type Move = { key: string; kind: 'glide' | 'unfold' | 'fold' | 'leave'; from: number; to: number; height: number; fade?: boolean };

/**
 * Works out how one list turns into another. Every row moves along the same curve from its old place to its new one, and a
 * row that comes or goes has no height at that end. That is what a real fold would look like, so rows never cross.
 *
 * @param before The rows on screen, top to bottom.
 * @param after The rows drawn now, top to bottom.
 * @param listed Whether a row that is not drawn is still in the list.
 */
export function planMoves(before: readonly Box[], after: readonly Box[], listed: (key: string) => boolean): Move[] {
  const drawn = new Set(after.map((box) => box.key));
  const afterEnd = after.length ? after[after.length - 1].top + after[after.length - 1].height : before[0]?.top ?? 0;
  // Rows that are listed but not drawn are further down than anything on screen, one after the other.
  const target = new Map(after.map((box) => [box.key, box]));
  const leaving: Box[] = [];
  let end = afterEnd;
  for (const box of before) {
    if (drawn.has(box.key) || !listed(box.key)) continue;
    target.set(box.key, { ...box, top: end });
    leaving.push(box);
    end += box.height;
  }
  const source = new Map(before.map((box) => [box.key, box.top]));
  const sequence = [...after, ...leaving];

  const moves: Move[] = [];
  let shared = -1;
  sequence.forEach((box, index) => { if (source.has(box.key)) shared = index; });
  let nextOld = 0;
  for (let index = shared; index >= 0; index -= 1) {
    const box = sequence[index];
    const from = source.get(box.key);
    if (from !== undefined) nextOld = from;
    if (drawn.has(box.key)) moves.push({ key: box.key, kind: from === undefined ? 'unfold' : 'glide', from: from ?? nextOld, to: box.top, height: box.height });
    else moves.push({ key: box.key, kind: 'leave', from: from ?? nextOld, to: target.get(box.key)?.top ?? end, height: box.height });
  }
  // Past the last row both lists share, the new ones follow the old list up in one piece.
  const last = before[before.length - 1];
  let start = last ? last.top + last.height : (after[0]?.top ?? 0) + 10;
  for (const box of sequence.slice(shared + 1)) {
    moves.push({ key: box.key, kind: 'glide', from: start, to: box.top, height: box.height, fade: true });
    start += box.height;
  }

  // A row that is gone folds away right under the shared row above it, and ahead of any new ones there.
  let gap = sequence[0]?.top ?? before[0]?.top ?? 0;
  for (const box of before) {
    const to = target.get(box.key);
    if (to) gap = to.top + to.height;
    else moves.push({ key: box.key, kind: 'fold', from: box.top, to: gap, height: box.height });
  }
  return moves;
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
 * Plays the moves on `body`, the element around the list. Calls `onend` once they are over, and returns a function that ends
 * them at once. `looks` are rows that were caught in the middle of an earlier move. They go on from there.
 */
export function playMoves(body: HTMLElement, moves: readonly Move[], rows: Map<string, HTMLElement>, looks: ReadonlyMap<string, Look>, floor: number, onend: () => void): () => void {
  const bodyTop = body.getBoundingClientRect().top;
  const seen = moves.filter((move) => Math.min(move.from, move.to) < floor && Math.max(move.from, move.to) + move.height > bodyTop);
  const layer = document.createElement('div');
  layer.className = 'leaving-rows';
  layer.setAttribute('aria-hidden', 'true');
  layer.inert = true;
  const running: Animation[] = [];
  for (const { key, kind, from, to, height, fade } of seen) {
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
    } else if (from === to && kind === 'glide' && !fade && !look) continue;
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

  let over = false;
  const finish = () => {
    if (over) return;
    over = true;
    for (const animation of running) animation.cancel();
    layer.remove();
    onend();
  };
  void Promise.allSettled(running.map((animation) => animation.finished)).then(finish);
  return finish;
}
