import { tick } from 'svelte';

export async function focusListboxOption(menuId: string, preferLast = false) {
  await tick();
  const menu = document.getElementById(menuId);
  if (!menu) return;

  const options = Array.from(menu.querySelectorAll<HTMLElement>('[role="option"]'));
  if (options.length === 0) return;

  const selected = options.find((option) => option.getAttribute('aria-selected') === 'true');
  const fallback = preferLast ? options[options.length - 1] : options[0];
  (selected ?? fallback).focus();
}

export function moveListboxFocus(event: KeyboardEvent, menuId: string) {
  const menu = document.getElementById(menuId);
  if (!menu) return;

  const options = Array.from(menu.querySelectorAll<HTMLElement>('[role="option"]'));
  if (options.length === 0) return;

  const activeIndex = Math.max(0, options.indexOf(document.activeElement as HTMLElement));
  const next =
    event.key === 'Home' ? 0
    : event.key === 'End' ? options.length - 1
    : event.key === 'ArrowDown' ? (activeIndex + 1) % options.length
    : event.key === 'ArrowUp' ? (activeIndex - 1 + options.length) % options.length
    : -1;
  if (next < 0) return;
  event.preventDefault();
  options[next].focus();
}

export function handleListboxOptionKeydown(
  event: KeyboardEvent,
  menuId: string,
  restoreFocus?: () => void,
) {
  if (event.key === 'Escape') {
    event.preventDefault();
    event.stopPropagation();
    restoreFocus?.();
    return;
  }

  moveListboxFocus(event, menuId);
}
