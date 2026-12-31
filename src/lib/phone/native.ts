import { isAndroid } from '../platform';

/** What the Android activity offers the phone layout. Absent in a browser, where each call does nothing. */
interface ShellBridge {
  haptic(kind: string): void;
  share(text: string): void;
  setTheme(dark: boolean, color: string): void;
  setDim(on: boolean, color: string): void;
  leave(): void;
  /** The dictation pill in CSS pixels of this page as "left,top,right,bottom", or "" while it is hidden. */
  pillRect(): string;
}

const bridge = (): ShellBridge | undefined =>
  isAndroid && typeof window !== 'undefined' ? (window as unknown as { VerenuShell?: ShellBridge }).VerenuShell : undefined;

export type HapticKind = 'tick' | 'light' | 'firm' | 'done';

/** A short vibration through the system's own effects, so the phone's touch feedback setting is respected. */
export function haptic(kind: HapticKind = 'light'): void {
  bridge()?.haptic(kind);
}

export const hasNativeShell = (): boolean => bridge() !== undefined;
export const leaveApp = (): void => bridge()?.leave();

/** A CSS color as Android's "#AARRGGBB". Null for anything that is not hex or rgb. */
export function androidColor(css: string): string | null {
  const text = css.trim();
  const hex = /^#([\da-f]{3,4}|[\da-f]{6}|[\da-f]{8})$/i.exec(text)?.[1];
  if (hex) {
    const full = hex.length < 6 ? [...hex].map((digit) => digit + digit).join('') : hex;
    return `#${full.slice(6) || 'ff'}${full.slice(0, 6)}`.toLowerCase();
  }
  const parts = /^rgba?\(/.test(text) ? text.match(/\d*\.?\d+/g)?.map(Number) : undefined;
  if (!parts || parts.length < 3) return null;
  const [r, g, b, a = 1] = parts;
  return `#${[a * 255, r, g, b].map((part) => Math.round(part).toString(16).padStart(2, '0')).join('')}`;
}

/** Dims the status bar along with the page while a sheet is open. */
export function setNativeDim(on: boolean): void {
  const shell = bridge();
  const color = shell?.setDim && androidColor(getComputedStyle(document.documentElement).getPropertyValue('--overlay'));
  if (color) shell.setDim(on, color);
}

/** Colors the status bar like the page. A theme can define its page color any way CSS allows, so read the result. */
export function setNativeTheme(dark: boolean): void {
  const shell = bridge();
  const color = shell && androidColor(getComputedStyle(document.body).backgroundColor);
  if (color) shell.setTheme(dark, color);
}

/** Opens the system share sheet. False when there is none, so the caller can copy instead. */
export function shareText(text: string): boolean {
  const shell = bridge();
  if (shell) {
    shell.share(text);
    return true;
  }
  if (typeof navigator !== 'undefined' && typeof navigator.share === 'function') {
    void navigator.share({ text }).catch(() => {});
    return true;
  }
  return false;
}

export function pillRect(): DOMRect | null {
  const [left, top, right, bottom] = (bridge()?.pillRect() ?? '').split(',').map(Number);
  return [left, top, right, bottom].every(Number.isFinite) && right > left ? new DOMRect(left, top, right - left, bottom - top) : null;
}

/** Runs `show` when someone taps the notification about a big sync, also if that is what opened the app. */
export function onShowSync(show: () => void): () => void {
  const asked = () => {
    const insets = (window as unknown as { VerenuInsets?: { takeShowSync?(): boolean } }).VerenuInsets;
    if (insets?.takeShowSync?.()) show();
  };
  asked();
  window.addEventListener('verenu-show-sync', asked);
  return () => window.removeEventListener('verenu-show-sync', asked);
}
