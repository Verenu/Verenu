import { currentSlot, currentTab, goTab, phone } from './phone.svelte';
import { haptic, hasNativeShell, leaveApp, setNativeDim } from './native';

const MENU = '.ui-dropdown-menu, [role="menu"]';
const live = (node: Element) => !node.closest('[inert]') && node.getClientRects().length > 0;

function topMenu(): HTMLElement | null {
  return [...document.querySelectorAll<HTMLElement>(MENU)].filter(live).pop() ?? null;
}

/** The dialog on top: the highest layer wins, and the later one wins a tie. */
function topDialog(): HTMLElement | null {
  let top: HTMLElement | null = null;
  let layer = -Infinity;
  for (const node of document.querySelectorAll<HTMLElement>('[aria-modal="true"]')) {
    if (!live(node)) continue;
    let z = 0;
    for (let at: Element | null = node; at; at = at.parentElement) {
      const own = Number.parseInt(getComputedStyle(at).zIndex, 10);
      if (Number.isFinite(own)) z = own;
    }
    if (z >= layer) { top = node; layer = z; }
  }
  return top;
}

const hook = () => [...document.querySelectorAll<HTMLElement>('[data-back]')].filter(live).pop() ?? null;

const escape = (node: HTMLElement) =>
  node.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));

/**
 * One step back: close the menu or popup on top, then the open page, then go to Home. False means there
 * is nothing left to close and the app should step aside.
 */
export function goBack(): boolean {
  const layer = topMenu() ?? topDialog();
  if (layer) {
    // Every popup already closes on Escape, including the ones that refuse while they save.
    escape(layer);
    haptic('light');
    return true;
  }
  const button = hook();
  if (button) {
    button.click();
    haptic('light');
    return true;
  }
  if (!phone.on) return false;
  const slot = currentSlot();
  if (slot?.open && !slot.split) {
    haptic('light');
    slot.close();
    return true;
  }
  if (currentTab() !== 'home') {
    goTab('home');
    return true;
  }
  return false;
}

/** The page under a back swipe follows the finger. Popups only close once the swipe is let go. */
function previewBack(progress: number | null): void {
  if (progress !== null && (topMenu() || topDialog() || hook())) return;
  const slot = currentSlot();
  if (slot?.open && !slot.split) slot.preview?.(progress);
}

/** Connects the system's back gesture, and dims the status bar while a popup is open. */
export function startBack(): () => void {
  const target = window as unknown as { __verenuBack?: (phase: string, progress: number) => void };
  target.__verenuBack = (phase, progress) => {
    if (phase === 'progress') previewBack(progress);
    else if (phase === 'cancel') previewBack(null);
    else if (!goBack()) leaveApp();
  };
  if (!hasNativeShell()) return () => { delete target.__verenuBack; };

  let raf = 0;
  let dimmed = false;
  const tell = () => {
    raf = 0;
    const dim = phone.on && topDialog() !== null;
    if (dim !== dimmed) setNativeDim((dimmed = dim));
  };
  const queue = () => { raf ||= requestAnimationFrame(tell); };
  // Popups come from many places, so watch for them instead of asking each one to report itself.
  const observer = new MutationObserver(queue);
  observer.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['aria-modal', 'inert'] });
  queue();
  return () => {
    delete target.__verenuBack;
    observer.disconnect();
    cancelAnimationFrame(raf);
  };
}
