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

export function menuKeys(event: KeyboardEvent, menu: HTMLElement | null | undefined) {
  const items = [...(menu?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])];
  const at = items.indexOf(document.activeElement as HTMLElement);
  const next =
    event.key === 'ArrowDown' ? (at + 1) % items.length
    : event.key === 'ArrowUp' ? (at <= 0 ? items.length : at) - 1
    : event.key === 'Home' ? 0
    : event.key === 'End' ? items.length - 1
    : -1;
  if (next < 0) return;
  event.preventDefault();
  items[next]?.focus();
}
