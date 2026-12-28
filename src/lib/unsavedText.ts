/**
 * Knows whether text typed in Verenu would be lost by a restart, so an update
 * can wait for it. A field counts from the first edit until its text is saved,
 * put back, emptied, or its form is closed.
 */
type Field = HTMLInputElement | HTMLTextAreaElement;

const TEXT_TYPES = new Set(['text', 'password', 'url', 'email', 'tel', 'number']);
/** Commands that receive typed text without keeping it. */
const NOT_A_SAVE = /^(get|list|check|test|validate|search|preview|set_unsaved)_/;
const RECHECK_MS = 500;

const originals = new WeakMap<Field, string>();
const edited = new Set<Field>();
let report: ((unsaved: boolean) => void) | null = null;
let reported = false;
let timer: ReturnType<typeof setInterval> | undefined;

function textField(target: EventTarget | null): Field | null {
  if (!(target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement)) return null;
  if (target.readOnly || target.closest('[data-throwaway-text]')) return null;
  if (target instanceof HTMLTextAreaElement) return target;
  const search = target.type === 'search' || target.inputMode === 'search' || /^search/i.test(target.placeholder);
  return !search && TEXT_TYPES.has(target.type) ? target : null;
}

function refresh() {
  for (const field of edited) {
    if (!field.isConnected || !field.value.trim() || field.value === originals.get(field)) edited.delete(field);
  }
  if (edited.size > 0) timer ??= setInterval(refresh, RECHECK_MS);
  else {
    clearInterval(timer);
    timer = undefined;
  }
  if (reported === edited.size > 0) return;
  reported = edited.size > 0;
  report?.(reported);
}

function onFocus(event: Event) {
  const field = textField(event.target);
  if (field && !edited.has(field)) originals.set(field, field.value);
}

function onInput(event: Event) {
  const field = textField(event.target);
  if (!field) return;
  if (!originals.has(field)) originals.set(field, '');
  edited.add(field);
  refresh();
}

function contains(value: unknown, text: string): boolean {
  if (typeof value === 'string') return value.trim() === text;
  if (typeof value === 'number') return String(value) === text;
  if (!value || typeof value !== 'object') return false;
  return Object.values(value).some((item) => contains(item, text));
}

/** Called after a command succeeded: a field whose text it carried is saved. */
export function noteSavedText(command: string, args: unknown): void {
  if (edited.size === 0 || NOT_A_SAVE.test(command)) return;
  for (const field of edited) {
    if (!contains(args, field.value.trim())) continue;
    originals.set(field, field.value);
    edited.delete(field);
  }
  refresh();
}

export function watchUnsavedText(onchange: (unsaved: boolean) => void): () => void {
  report = onchange;
  document.addEventListener('focusin', onFocus, true);
  document.addEventListener('input', onInput, true);
  return () => {
    document.removeEventListener('focusin', onFocus, true);
    document.removeEventListener('input', onInput, true);
    edited.clear();
    refresh();
    report = null;
  };
}
