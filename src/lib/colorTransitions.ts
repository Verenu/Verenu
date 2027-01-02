import type { TokenTarget } from './accentTheme';

let sheet: HTMLStyleElement | null = null;
let timer: ReturnType<typeof setTimeout> | undefined;
const HOLD_MS = 300;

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
