import { reducedMotionEnabled } from '../motion';

export interface Spring { stop(): void }

export function spring(
  from: number,
  to: number,
  velocity: number,
  onframe: (value: number) => void,
  ondone: () => void = () => {},
  { k = 380, c = 36 }: { k?: number; c?: number } = {},
): Spring {
  if (reducedMotionEnabled()) {
    onframe(to);
    ondone();
    return { stop() {} };
  }
  let x = from;
  let v = velocity;
  let last = 0;
  let raf = 0;
  const step = (now: number) => {
    let left = last ? Math.min(0.064, (now - last) / 1000) : 0.008;
    last = now;
    while (left > 0) {
      const dt = Math.min(left, 0.004);
      v += (-k * (x - to) - c * v) * dt;
      x += v * dt;
      left -= dt;
    }
    if (Math.abs(x - to) < 0.0012 && Math.abs(v) < 0.02) {
      onframe(to);
      ondone();
      return;
    }
    onframe(x);
    raf = requestAnimationFrame(step);
  };
  onframe(from);
  raf = requestAnimationFrame(step);
  return { stop() { cancelAnimationFrame(raf); } };
}
