/** How long typed letters count as one word. */
const PAUSE_MS = 700;

/** The option that fits what was typed: its start first, then the start of a later word, then anywhere in it. */
export function closestOption(labels: string[], typed: string, from = 0): number {
  const plain = (text: string) => text.normalize('NFD').replace(/\p{M}/gu, '').trim().toLowerCase();
  const wanted = plain(typed);
  if (!wanted) return -1;
  const names = labels.map(plain);
  const order = names.map((_, i) => (from + i) % names.length);
  const fits: ((name: string) => boolean)[] = [
    (name) => name.startsWith(wanted),
    (name) => name.split(/[^\p{L}\p{N}]+/u).some((word) => word.startsWith(wanted)),
    (name) => name.includes(wanted),
  ];
  for (const fit of fits) {
    const found = order.find((i) => fit(names[i]));
    if (found !== undefined) return found;
  }
  return -1;
}

/** Typing in an open list goes to the closest option. The same letter again goes to the next one that starts with it. */
export function createTypeToFind(now: () => number = () => performance.now()) {
  let typed = '';
  let last = -Infinity;
  return {
    /** Whether this key belongs to a search. A space only does in the middle of one, because it also picks an option. */
    takes(event: Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'metaKey' | 'altKey' | 'isComposing'>): boolean {
      if ([...event.key].length !== 1 || event.ctrlKey || event.metaKey || event.altKey || event.isComposing) return false;
      return event.key !== ' ' || (typed !== '' && now() - last < PAUSE_MS);
    },
    reset() { typed = ''; last = -Infinity; },
    /** The option to go to, or -1 to stay. */
    find(key: string, labels: string[], current: number): number {
      const again = now() - last < PAUSE_MS;
      last = now();
      typed = again ? typed + key : key;
      const letters = [...typed.toLowerCase()];
      if (letters.every((letter) => letter === letters[0])) {
        const start = letters.length === 1 && current < 0 ? 0 : current + 1;
        const doubled = letters.length > 1 ? closestStart(labels, typed) : -1;
        return doubled >= 0 ? doubled : closestOption(labels, letters[0], start);
      }
      return closestOption(labels, typed, Math.max(0, current));
    },
  };
}

function closestStart(labels: string[], typed: string): number {
  return labels.findIndex((label) => label.toLowerCase().startsWith(typed.toLowerCase()));
}
