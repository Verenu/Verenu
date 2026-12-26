/** Color math on six-digit hex values. Contrast follows WCAG 2. */

export const READABLE = 4.5;
export const COMFORTABLE = 7;
/** Enough for icons, toggles, and focus rings, not for text. */
export const VISIBLE = 3;

export function channels(hex: string): number[] {
  return [1, 3, 5].map((offset) => Number.parseInt(hex.slice(offset, offset + 2), 16));
}

export function mixHex(from: string, to: string, amount: number): string {
  const target = channels(to);
  const mixed = channels(from).map((value, index) => Math.round(value + (target[index] - value) * amount));
  return `#${mixed.map((value) => value.toString(16).padStart(2, '0')).join('')}`;
}

export function relativeLuminance(hex: string): number {
  const channels = [1, 3, 5].map((offset) => {
    const value = Number.parseInt(hex.slice(offset, offset + 2), 16) / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return channels[0] * 0.2126 + channels[1] * 0.7152 + channels[2] * 0.0722;
}

export function contrast(a: string, b: string): number {
  const [light, dark] = [relativeLuminance(a), relativeLuminance(b)].sort((x, y) => y - x);
  return (light + 0.05) / (dark + 0.05);
}

export function worstContrast(color: string, surfaces: readonly string[]): number {
  return Math.min(...surfaces.map((surface) => contrast(color, surface)));
}

/** The first step from `color` toward `toward` that is readable on every surface, or `toward` itself. */
export function readableOn(color: string, surfaces: readonly string[], minimum: number, toward: string): string {
  for (let step = 0; step < 20; step += 1) {
    const candidate = step === 0 ? color : mixHex(color, toward, step * 0.05);
    if (worstContrast(candidate, surfaces) >= minimum) return candidate;
  }
  return toward;
}

/** The first step from `color` toward `toward` that is readable on `paper` tinted with that same color, as in a badge. */
export function readableOnWash(color: string, paper: string, wash: number, toward: string): string {
  for (let step = 0; step < 20; step += 1) {
    const candidate = step === 0 ? color : mixHex(color, toward, step * 0.05);
    if (contrast(candidate, mixHex(paper, candidate, wash)) >= READABLE) return candidate;
  }
  return toward;
}
