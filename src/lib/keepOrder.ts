/**
 * The most keys that come in the same order in both lists. Only these can slide to a new place without crossing each other.
 */
export function keepOrder(before: readonly string[], after: readonly string[]): Set<string> {
  const place = new Map(before.map((key, index) => [key, index]));
  const shared = after.filter((key) => place.has(key));
  const length: number[] = [];
  const previous: number[] = [];
  let best = -1;
  shared.forEach((key, i) => {
    length[i] = 1;
    previous[i] = -1;
    for (let j = 0; j < i; j += 1) {
      if (place.get(shared[j])! < place.get(key)! && length[j] >= length[i]) {
        length[i] = length[j] + 1;
        previous[i] = j;
      }
    }
    if (best < 0 || length[i] > length[best]) best = i;
  });
  const kept = new Set<string>();
  for (let i = best; i >= 0; i = previous[i]) kept.add(shared[i]);
  return kept;
}
