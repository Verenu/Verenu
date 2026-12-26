import type { TokenTarget } from './accentTheme';

let sheet: HTMLStyleElement | null = null;
let timer: ReturnType<typeof setTimeout> | undefined;
/** Taking the rule away restyles the page once more, so that waits until nothing is moving. */
const HOLD_MS = 300;

/**
 * Controls fade their colors on hover. When every color changes at once those fades start together, so text trails
 * behind its background and the window repaints for several frames. Until the new colors are on screen, only
 * movement and opacity may animate.
 */
export function skipColorTransitions(root: TokenTarget): void {
  if (typeof document === 'undefined' || root !== document.documentElement) return;
  if (!sheet) {
    sheet = document.createElement('style');
    sheet.textContent = '*, *::before, *::after { transition-property: transform, translate, scale, opacity !important; }';
  }
  if (!sheet.isConnected) document.head.append(sheet);
  clearTimeout(timer);
  timer = setTimeout(() => sheet?.remove(), HOLD_MS);
}
