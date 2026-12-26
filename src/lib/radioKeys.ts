/** Arrow keys move through a radio group and select, like native radio buttons. */
export function radioKeydown<T>(event: KeyboardEvent, items: readonly T[], index: number, select: (item: T) => void): void {
  const step = event.key === 'ArrowRight' || event.key === 'ArrowDown' ? 1
    : event.key === 'ArrowLeft' || event.key === 'ArrowUp' ? -1 : 0;
  if (!step) return;
  event.preventDefault();
  const next = (index + step + items.length) % items.length;
  (event.currentTarget as HTMLElement).closest('[role="radiogroup"]')?.querySelectorAll<HTMLElement>('[role="radio"]')[next]?.focus();
  select(items[next]);
}
