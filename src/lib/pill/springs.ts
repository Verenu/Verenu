export type Feel = readonly [
  omega: number,
  damping: number,
];

export const FEELS = {
  grow: [18.5, 0.82], shrink: [23, 0.9], fold: [33, 0.92], open: [15.5, 0.84],
  ink0: [28, 0.84], ink1: [26, 0.84], ink2: [24, 0.84], ink3: [22, 0.84],
  voice: [85, 1], glow: [30, 1], enter: [40, 1], leave: [46, 1],
  fadeIn: [28, 1], fadeOut: [70, 1], move: [26, 0.9], tint: [26, 1],
  fly: [13, 0.86], flip: [20, 0.72],
} as const satisfies Record<string, Feel>;

export function createSprings<Name extends string>(count: number, feels: Record<Name, Feel>) {
  const names = Object.keys(feels) as Name[];
  const position = new Float64Array(count);
  const velocity = new Float64Array(count);
  const target = new Float64Array(count);
  const near = new Float64Array(count).fill(0.05);
  const ambient = new Uint8Array(count);
  const feel = new Uint8Array(count);
  const step = new Float64Array(names.length * 4);

  function prepare(dt: number) {
    for (let f = 0; f < names.length; f++) {
      const [omega, damping] = feels[names[f]];
      const o = f * 4;
      const decay = Math.exp(-damping * omega * dt);
      if (damping >= 1) {
        step[o] = decay * (1 + omega * dt);
        step[o + 1] = decay * dt;
        step[o + 2] = -decay * omega * omega * dt;
        step[o + 3] = decay * (1 - omega * dt);
      } else {
        const d = omega * Math.sqrt(1 - damping * damping);
        const sin = Math.sin(d * dt);
        const cos = Math.cos(d * dt);
        const r = (damping * omega) / d;
        step[o] = decay * (cos + r * sin);
        step[o + 1] = (decay * sin) / d;
        step[o + 2] = ((-decay * omega * omega) / d) * sin;
        step[o + 3] = decay * (cos - r * sin);
      }
    }
  }

  return {
    position,
    velocity,
    target,
    near,
    ambient,
    aim(i: number, to: number, name: Name) {
      target[i] = to;
      feel[i] = names.indexOf(name);
    },
    snap(i: number, to: number) {
      target[i] = position[i] = to;
      velocity[i] = 0;
    },
    advance(dt: number): boolean {
      prepare(dt);
      let still = true;
      for (let i = 0; i < count; i++) {
        const x = position[i] - target[i];
        const s = velocity[i];
        if (x === 0 && s === 0) continue;
        const o = feel[i] * 4;
        const nextX = step[o] * x + step[o + 1] * s;
        const nextS = step[o + 2] * x + step[o + 3] * s;
        const e = near[i];
        if (Math.abs(nextX) < e && Math.abs(nextS) < e * 24) {
          position[i] = target[i];
          velocity[i] = 0;
        } else {
          position[i] = target[i] + nextX;
          velocity[i] = nextS;
          if (!ambient[i]) still = false;
        }
      }
      return still;
    },
  };
}
