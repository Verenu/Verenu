import { hasNativeShell, pillRect } from './native';

const ROW = 60;
const GAP = 8;
const EDGE = 4;

export type PillSpace = { left: number; right: number; lift: number };

export function pillSpace(pill: { left: number; top: number; right: number; bottom: number } | null, width: number, height: number): PillSpace {
  const none = { left: 0, right: 0, lift: 0 };
  if (!pill || pill.top >= height - EDGE || pill.bottom <= height - ROW) return none;
  const middle = (pill.left + pill.right) / 2;
  if (middle > width * 0.7) return { ...none, right: Math.max(0, Math.round(width - pill.left - 12 + GAP)) };
  if (middle < width * 0.3) return { ...none, left: Math.max(0, Math.round(pill.right - 12 + GAP)) };
  return { ...none, lift: Math.max(0, Math.round(height - pill.top + GAP)) };
}

export function startPill(): () => void {
  if (!hasNativeShell()) return () => {};
  const root = document.documentElement;
  const place = () => {
    const open = root.dataset.phone === 'true' && root.dataset.keyboard === 'open';
    const space = pillSpace(open ? pillRect() : null, innerWidth, innerHeight);
    for (const [side, value] of Object.entries(space)) {
      const next = `${value}px`;
      if (root.style.getPropertyValue(`--pill-${side}`) !== next) root.style.setProperty(`--pill-${side}`, next);
    }
  };
  const timer = setInterval(() => { if (!document.hidden) place(); }, 250);
  return () => clearInterval(timer);
}
