/** Rows drawn beyond each edge of the viewport, in pixels. */
const OVERSCAN = 600;

export interface VirtualView {
  start: number;
  end: number;
  above: number;
  below: number;
}

/** Running offsets: `tops[i]` is where item `i` starts, and the last entry is the full height. */
export function offsets(count: number, heightOf: (index: number) => number): Float64Array {
  const tops = new Float64Array(count + 1);
  for (let index = 0; index < count; index += 1) tops[index + 1] = tops[index] + heightOf(index);
  return tops;
}

/** The item covering `y`, clamped to the list. */
export function indexAt(tops: Float64Array, y: number): number {
  let low = 0;
  let high = tops.length - 2;
  if (high < 0) return 0;
  while (low < high) {
    const mid = (low + high + 1) >> 1;
    if (tops[mid] <= y) low = mid;
    else high = mid - 1;
  }
  return low;
}

/** Which items to draw for a list scrolled `scrolled` pixels past its top. */
export function viewFor(tops: Float64Array, scrolled: number, viewport: number, overscan = OVERSCAN): VirtualView {
  const count = tops.length - 1;
  if (count <= 0) return { start: 0, end: 0, above: 0, below: 0 };
  const start = indexAt(tops, scrolled - overscan);
  const end = indexAt(tops, scrolled + viewport + overscan) + 1;
  return { start, end, above: tops[start], below: tops[count] - tops[end] };
}
