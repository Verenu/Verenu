import { MOTION_MS } from '../../motion';

export type Order = readonly [time: number, id: number];

export type Box = { key: string; top: number; height: number; order: Order };

export type Move = { key: string; kind: 'glide' | 'unfold' | 'fold' | 'leave'; from: number; to: number; height: number; fade?: boolean };

export function planMoves(before: readonly Box[], after: readonly Box[], listed: (key: string) => boolean): Move[] {
  const old = new Map(before.map((box) => [box.key, box]));
  const drawn = new Map(after.map((box) => [box.key, box]));
  const all = [...after, ...before.filter((box) => !drawn.has(box.key))]
    .sort((a, b) => b.order[0] - a.order[0] || b.order[1] - a.order[1]);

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

export type Look = { clipPath: string; opacity: string };

const DURATION = MOTION_MS.panel + 140;
const EASING = 'cubic-bezier(0.4, 0.1, 0.1, 1)';
const OPEN = 'inset(0 -10px 0% -10px)';
const SHUT = 'inset(0 -10px 100% -10px)';

export function lookOf(row: Element): Look | null {
  if (!row.getAnimations().length) return null;
  const { clipPath, opacity } = getComputedStyle(row);
  return clipPath === 'none' && opacity === '1' ? null : { clipPath: clipPath === 'none' ? OPEN : clipPath, opacity };
}

export function playMoves(body: HTMLElement, moves: readonly Move[], rows: Map<string, HTMLElement>, looks: ReadonlyMap<string, Look>, onend: () => void): { end: () => void; join: (row: HTMLElement) => void } {
  const bodyTop = body.getBoundingClientRect().top;
  const layer = document.createElement('div');
  layer.className = 'leaving-rows';
  layer.setAttribute('aria-hidden', 'true');
  layer.inert = true;
  const running: Animation[] = [];
  const pushing = moves.some((move) => move.kind === 'leave');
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
