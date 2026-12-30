/**
 * The nightly picture in the top corner of the sidebar: a lake at night, drawn from numbers so it needs no image file.
 * Colors are custom properties set in NightlyArt.svelte. The same seeds give the same picture every time.
 */
export const LAKE_WIDTH = 220;
export const LAKE_HEIGHT = 88;
/** Sky above the picture's top edge. Only macOS shows it, behind the traffic lights. */
export const SKY_ABOVE = 22;

type Point = [x: number, y: number];
type Stop = [offset: number, color: string, opacity?: number];
type Random = () => number;
/** Two drawings of the same size, one over the other, so the detailed one is not painted again for every ripple. */
export type Picture = { still: string; moving: string };

const SHORE_Y = 39;
const MOON = { x: 152, y: 13, r: 5.2 };
const TURN = 6.283;

function seeded(seed: number): Random {
  let state = seed;
  return () => {
    state = (Math.imul(state ^ (state >>> 15), 1 | state) + 0x6d2b79f5) | 0;
    return ((state ^ (state >>> 14)) >>> 0) / 4294967296;
  };
}

const round = (value: number) => +value.toFixed(2);
const line = (points: Point[]) => `M${points.map(([x, y]) => `${round(x)} ${round(y)}`).join('L')}`;
const id = (name: string) => `nightly-${name}`;
const fill = (name: string) => `url(#${id(name)})`;

/** A sliver with pointed ends, which is how light and ripples look on water seen from the side. */
function lens(x: number, y: number, width: number, height: number): string {
  const [left, right] = [round(x - width / 2), round(x + width / 2)];
  return `M${left} ${round(y)}Q${round(x)} ${round(y - height)} ${right} ${round(y)}Q${round(x)} ${round(y + height)} ${left} ${round(y)}z`;
}

// ---------- Definitions ----------

const stops = (list: Stop[]) => list
  .map(([offset, color, opacity]) => `<stop offset="${offset}" stop-color="var(--${color})"${opacity === undefined ? '' : ` stop-opacity="${opacity}"`}/>`)
  .join('');
const linear = (name: string, y1: number, y2: number, list: Stop[]) =>
  `<linearGradient id="${id(name)}" gradientUnits="userSpaceOnUse" x1="0" y1="${y1}" x2="0" y2="${y2}">${stops(list)}</linearGradient>`;
const radial = (name: string, x: number, y: number, r: number, list: Stop[]) =>
  `<radialGradient id="${id(name)}" gradientUnits="userSpaceOnUse" cx="${x}" cy="${y}" r="${r}">${stops(list)}</radialGradient>`;
const blur = (name: string, x: number, y = x) =>
  `<filter id="${id(name)}" filterUnits="userSpaceOnUse" x="-20" y="-20" width="260" height="130"><feGaussianBlur stdDeviation="${x} ${y}"/></filter>`;

// ---------- Land ----------

/** Splits every segment in two and nudges the middle, again and again, until a few points look like a ridge. */
function roughen(random: Random, points: Point[], amount: number, passes = 5): Point[] {
  let result = points;
  for (let pass = 0, nudge = amount; pass < passes; pass++, nudge *= 0.5) {
    result = result.flatMap((point, index) => {
      const next = result[index + 1];
      return next ? [point, [(point[0] + next[0]) / 2, (point[1] + next[1]) / 2 + (random() - 0.5) * nudge] as Point] : [point];
    });
  }
  return result;
}

/** A mountain range, and the moonlit face on the side of each peak that looks at the moon. */
function range(seed: number, outline: Point[], amount: number, faceHeight: number): { shape: string; lit: string } {
  const random = seeded(seed);
  const ridge = roughen(random, outline, amount);
  let lit = '';
  for (let i = 6; i < ridge.length - 6; i++) {
    const peak = ridge[i];
    if (peak[1] !== Math.min(...ridge.slice(i - 6, i + 7).map((point) => point[1]))) continue;
    const step = peak[0] < MOON.x ? 1 : -1;
    const slope = [peak];
    for (let j = i; ridge[j + step] && ridge[j + step][1] <= ridge[j][1] + 1.6 && ridge[j + step][1] >= ridge[j][1] - 0.8 && Math.abs(j - i) < 20;) {
      j += step;
      slope.push(ridge[j]);
    }
    const foot = slope[slope.length - 1];
    if (slope.length < 4 || foot[1] - peak[1] < 2) continue;
    const drop = Math.min(faceHeight, foot[1] - peak[1] + faceHeight * 0.6);
    // Back up to the peak in a zigzag, like a rib of rock.
    for (let k = 1; k < 7; k++) {
      const t = k / 7;
      slope.push([
        foot[0] + (peak[0] - foot[0]) * (t * 0.86 + 0.14) + (k % 2 ? 1 : -1) * (0.3 + random() * 0.45),
        foot[1] + drop * (1 - t) * 0.75 + (peak[1] - foot[1]) * t + (random() - 0.5) * 0.6,
      ]);
    }
    lit += `${line(slope)}z`;
  }
  return { shape: `${line(ridge)}V${SHORE_Y + 0.5}H-4z`, lit };
}

/** A pine with drooping boughs and uneven sides. */
function pine(random: Random, x: number, base: number, height: number): string {
  const width = height * (0.17 + random() * 0.05);
  const boughs = Math.max(3, Math.round(height / 1.5));
  const lean = (random() - 0.5) * height * 0.03;
  let left = '';
  let right = '';
  for (let i = 1; i <= boughs; i++) {
    const t = i / boughs;
    const y = base - height * (1 - t * 0.93);
    const reach = width * Math.pow(t, 0.85);
    const [a, b] = [reach * (0.65 + random() * 0.55), reach * (0.65 + random() * 0.55)];
    const trunk = x + lean * (1 - t);
    left += `L${round(trunk - a)} ${round(y + 0.35)}L${round(trunk - a * 0.38)} ${round(y - 0.12)}`;
    right = `L${round(trunk + b * 0.38)} ${round(y - 0.12)}L${round(trunk + b)} ${round(y + 0.35)}${right}`;
  }
  return `M${round(x + lean)} ${round(base - height)}${left}L${round(x - 0.25)} ${round(base + 0.6)}H${round(x + 0.25)}${right}z`;
}

// ---------- Sky ----------

const CASSIOPEIA: [x: number, y: number, size: number][] = [
  [116, 8.4, 0.62], [120.4, 12.6, 0.7], [125.2, 9.9, 0.78], [129.8, 13.8, 0.58], [134.2, 10.4, 0.55],
];

/** Stars in the sky above the picture, clear of the traffic lights. */
const HIGH_STARS: [x: number, y: number, r: number][] = [
  [12, -3, 0.3], [84, -9, 0.4], [97, -15, 0.3], [109, -6, 0.45], [128, -17, 0.35], [139, -8, 0.3],
  [160, -13, 0.55], [176, -6, 0.35], [188, -16, 0.3], [201, -10, 0.5], [213, -18, 0.3],
];

/** Bright stars above the peaks twinkle. The rest hold still behind the mountains. */
function stars(): Picture {
  const random = seeded(77);
  let still = '';
  let moving = '';
  for (let i = 0; i < 95; i++) {
    const x = random() * LAKE_WIDTH;
    const y = Math.pow(random(), 1.25) * 29;
    const bright = Math.pow(random(), 5);
    const behindName = x > 10 && x < 108 && y > 12;
    if (Math.hypot(x - MOON.x, y - MOON.y) < 13 || (behindName && bright > 0.02)) continue;
    const opacity = (0.22 + bright * 0.65) * (behindName ? 0.5 : 1);
    const star = (motion: string) => `<circle cx="${round(x)}" cy="${round(y)}" r="${round(0.22 + bright * 0.42)}" opacity="${round(opacity)}"${motion}/>`;
    if (bright > 0.12 && y < 17) moving += star(` class="star" style="--i:${i % 6}"`);
    else still += star('');
  }
  for (const [x, y, r] of HIGH_STARS) still += `<circle cx="${x}" cy="${y}" r="${r}" opacity="${round(r * 1.2)}"/>`;
  CASSIOPEIA.forEach(([x, y, size], i) => {
    still += `<circle cx="${x}" cy="${y}" r="${round(size * 4)}" fill="${fill(`star${i}`)}"/>`;
    moving += `<circle cx="${x}" cy="${y}" r="${round(size * 0.8)}" opacity=".95" class="star" style="--i:${i}"/>`;
  });
  return { still: `<g fill="var(--star)">${still}</g>`, moving: `<g fill="var(--star)">${moving}</g>` };
}

/** Seas laid out like the real near side, craters, and rays around the big southern one. Positions are in moon radii. */
function moon(): string {
  const random = seeded(19);
  const at = (x: number, y: number) => `${round(MOON.x + x * MOON.r)} ${round(MOON.y + y * MOON.r)}`;
  const sea = (x: number, y: number, rx: number, ry: number, turn = 0) => {
    const points = Array.from({ length: 14 }, (_, i) => {
      const angle = (i / 14) * TURN;
      const wobble = 0.82 + random() * 0.34;
      const [u, v] = [Math.cos(angle) * rx * wobble, Math.sin(angle) * ry * wobble];
      return at(x + u * Math.cos(turn) - v * Math.sin(turn), y + u * Math.sin(turn) + v * Math.cos(turn));
    });
    return `M${points.join('L')}z`;
  };
  const east = sea(-0.3, -0.46, 0.27, 0.22, -0.3) + sea(0.2, -0.42, 0.19, 0.17) + sea(0.42, -0.16, 0.23, 0.18, 0.5)
    + sea(0.66, -0.02, 0.13, 0.2, -0.3) + sea(0.52, 0.17, 0.11, 0.14) + sea(0.04, -0.3, 0.14, 0.1) + sea(0.79, -0.36, 0.08, 0.12, 0.3);
  const west = sea(-0.62, -0.08, 0.24, 0.42, 0.15) + sea(-0.36, 0.1, 0.26, 0.2) + sea(-0.24, 0.4, 0.2, 0.15, 0.2) + sea(-0.55, 0.44, 0.11, 0.12);

  let rays = '';
  for (let i = 0; i < 11; i++) {
    const angle = (i / 11) * TURN + random() * 0.3;
    const length = 0.2 + random() * 0.42;
    rays += `M${at(-0.1 + Math.cos(angle) * 0.07, 0.7 + Math.sin(angle) * 0.07)}L${at(-0.1 + Math.cos(angle) * length, 0.7 + Math.sin(angle) * length)}`;
  }

  const craters = [
    [-0.1, 0.7, 0.055], [-0.42, -0.12, 0.05], [-0.68, -0.24, 0.035], [0.12, 0.42, 0.05], [0.3, 0.55, 0.06], [0.05, 0.12, 0.04],
    [0.42, 0.74, 0.045], [-0.42, 0.68, 0.04], [0.02, -0.74, 0.045], [0.5, -0.66, 0.04], [0.18, 0.2, 0.035], [0.62, 0.48, 0.045],
  ];
  const circles = (offset: number, scale: number) => craters
    .map(([x, y, r]) => `<circle cx="${round(MOON.x + x * MOON.r - offset)}" cy="${round(MOON.y + y * MOON.r + offset)}" r="${round(r * MOON.r * scale)}"/>`)
    .join('');

  return `<circle cx="${MOON.x}" cy="${MOON.y}" r="${MOON.r}" fill="${fill('moon')}"/><g clip-path="${fill('moon-clip')}">`
    + `<g filter="${fill('blur-sea')}"><path d="${east}" fill="var(--sea)" opacity=".85"/><path d="${west}" fill="var(--sea)" opacity=".62"/></g>`
    + `<path d="${rays}" stroke="var(--moon)" stroke-width=".11" stroke-linecap="round" opacity=".6"/>`
    + `<g fill="var(--moon)">${circles(0.06, 0.95)}</g><g fill="var(--sea)" opacity=".5">${circles(0, 0.72)}</g>`
    + `<circle cx="${MOON.x}" cy="${MOON.y}" r="${MOON.r}" fill="${fill('limb')}"/></g>`;
}

// ---------- Water ----------

/** The moon's path: glints packed at the horizon, wider and looser toward the viewer. */
function moonPath(random: Random): string {
  let result = '';
  for (let y = SHORE_Y + 0.9, row = 0; y < 84; row++) {
    const t = (y - SHORE_Y) / 45;
    const spread = 2.2 + t * 13 + (row % 3) * 1.1;
    let glints = '';
    for (let j = 0; j < 3 + Math.floor(t * 3); j++) {
      const off = (random() + random() + random()) / 1.5 - 1;
      glints += lens(
        MOON.x + off * spread * 1.5,
        y + (random() - 0.5) * 0.5,
        (1.6 + t * 8) * (0.45 + random()) * (1.1 - Math.abs(off) * 0.6),
        0.3 + t * 0.75,
      );
    }
    if (random() < 0.85) glints += lens(MOON.x + (random() - 0.5) * spread * 0.5, y, (3.2 + t * 11) * (0.6 + random() * 0.6), 0.42 + t * 0.85);
    result += `<path class="glint" style="--i:${row}" d="${glints}" opacity="${round(1 - t * 0.55)}"/>`;
    y += 0.85 + t * 2.6;
  }
  return result;
}

/** Left edge and height of the five bars of the logo, where Brand.svelte draws them. */
const LOGO_BARS: Point[] = [[16, 6.6], [21.1, 13.2], [26.2, 19.6], [31.31, 11.3], [36.41, 5.9]];
const LOGO_BAR_WIDTH = 3.59;

/** The logo stands on the far shore, so the lake mirrors it. All bars share one wobble, as the same ripples cross them. */
function logoReflection(random: Random): string {
  const wobble = (y: number) => (0.04 + y * 0.045) * Math.sin(y * 1.75 + 0.6) + y * 0.018 * Math.sin(y * 3.3 + 2);
  const radius = LOGO_BAR_WIDTH / 2;
  const top = SHORE_Y + 0.35;
  return LOGO_BARS.map(([x, height], bar) => {
    const center = x + radius;
    const depth = height * 0.92;
    const halfWidth = (y: number) => {
      if (y > depth - radius) return radius * Math.sqrt(Math.max(0, 1 - ((y - depth + radius) / radius) ** 2));
      return y < radius * 0.55 ? radius * (0.8 + (0.2 * y) / (radius * 0.55)) : radius;
    };
    const left: Point[] = [];
    const right: Point[] = [];
    for (let y = 0; y <= depth; y += 0.3) {
      const half = halfWidth(y);
      const ripple = 0.02 + y * 0.016;
      left.push([center + wobble(y) - half - ripple * Math.sin(y * 2.9 + bar), top + y]);
      right.unshift([center + wobble(y) + half + ripple * Math.sin(y * 2.5 + bar * 2 + 1), top + y]);
    }
    // Ripples cut through the bar, and slivers of it come loose further from the shore.
    let cuts = '';
    let loose = '';
    for (let y = 2.2 + random() * 0.6; y < depth + 1;) {
      const t = y / 14;
      if (y < depth - 1) cuts += lens(center + wobble(y) + (random() - 0.5) * (1 + t * 1.6), top + y, LOGO_BAR_WIDTH * (0.6 + t * 0.75 + random() * 0.4), 0.2 + t * 0.95);
      if (y > depth * 0.6) loose += lens(center + wobble(y + 0.6) * 1.3 + (random() - 0.5) * 0.9, top + y + 0.75, LOGO_BAR_WIDTH * (0.55 + random() * 0.4 + t * 0.25), 0.28 + t * 0.4);
      y += 1.35 + t * 1.2 + random() * 0.5;
    }
    return `<g class="glint" style="--i:${bar}"><path d="${line([...left, ...right])}z" fill="${fill('reflection')}"/>`
      + `<path d="${cuts}" fill="${fill('ripple')}"/><path d="${loose}" fill="${fill('reflection')}" opacity=".75"/></g>`;
  }).join('');
}

/** A rowing boat with one person, drawn around its own middle. */
const BOAT_SHADOW = `<path d="${lens(0.2, 1.5, 13, 0.7)}" fill="var(--near)" opacity=".55"/>`;
const BOAT = '<g class="boat">'
  + '<path d="M-5.6-1.35Q-3.4-.35 0-.35T5.8-1.6Q4.7 1 2.7 1.1H-2.8Q-4.8.9-5.6-1.35z" fill="var(--near)"/>'
  + '<path d="M-1.5 0c-.2-1.9.2-3.2 1.3-3.5 1-.1 1.7 1 1.9 3.5z" fill="var(--near)"/><circle cx=".1" cy="-4.35" r=".88" fill="var(--near)"/>'
  + '<path d="M.6-2.3-5.2 1.5" stroke="var(--near)" stroke-width=".38" stroke-linecap="round"/>'
  + '<g fill="none" stroke="var(--rim)" stroke-width=".28" stroke-linecap="round" opacity=".9">'
  + '<path d="M.45-5.1a.85.85 0 0 1 .4 1.15M.75-3.1c.5.5.7 1.4.8 2.5M1.2-.42Q3.8-.7 5.7-1.55"/></g></g>';

// ---------- The picture ----------

const WATER = `M0 ${SHORE_Y}H${LAKE_WIDTH}V${LAKE_HEIGHT}H0z`;

function definitions(): string {
  const glow = (name: string, x: number, y: number, list: Stop[]) => radial(name, x, y, 46, list);
  return [
    linear('sky', 0, SHORE_Y, [[0, 'sky-top'], [0.55, 'sky'], [1, 'sky-low']]),
    linear('water', SHORE_Y, 86, [[0, 'water-far'], [0.3, 'water'], [1, 'water-near']]),
    linear('far', 18, SHORE_Y, [[0, 'far'], [1, 'far-low']]),
    linear('far-lit', 18, 36, [[0, 'far-lit', 0.95], [1, 'far-lit', 0]]),
    linear('hills', 26, SHORE_Y, [[0, 'hills'], [1, 'hills-low']]),
    linear('hills-lit', 27, 38, [[0, 'hills-lit', 0.8], [1, 'hills-lit', 0]]),
    glow('halo', MOON.x, MOON.y, [[0, 'halo', 0.55], [0.14, 'halo', 0.3], [0.42, 'halo', 0.1], [1, 'halo', 0]]),
    glow('water-glow', MOON.x, SHORE_Y, [[0, 'halo', 0.42], [0.5, 'halo', 0.12], [1, 'halo', 0]]),
    radial('moon', MOON.x + 1.4, MOON.y - 1.2, MOON.r * 1.7, [[0, 'moon'], [0.55, 'moon'], [1, 'moon-edge']]),
    radial('limb', MOON.x + 1.3, MOON.y - 1.1, MOON.r * 1.33, [[0, 'sea', 0], [0.62, 'sea', 0], [0.86, 'sea', 0.35], [1, 'sea', 0.85]]),
    ...CASSIOPEIA.map(([x, y, size], i) => radial(`star${i}`, x, y, size * 4, [[0, 'star', 0.32], [0.4, 'star', 0.09], [1, 'star', 0]])),
    `<radialGradient id="${id('calm')}">${stops([[0, 'calm', 0.84], [0.35, 'calm', 0.76], [0.6, 'calm', 0.46], [0.82, 'calm', 0.13], [1, 'calm', 0]])}</radialGradient>`,
    blur('blur-sea', 0.2),
    blur('blur-mist', 5, 1.1),
    blur('blur-water', 0.9, 0.45),
    `<clipPath id="${id('moon-clip')}"><circle cx="${MOON.x}" cy="${MOON.y}" r="${MOON.r}"/></clipPath>`,
    `<clipPath id="${id('water-clip')}"><path d="${WATER}"/></clipPath>`,
  ].join('');
}

export function moonlitLake(): Picture {
  const random = seeded(4);
  const y = SHORE_Y;
  const far = range(12, [
    [-4, 29], [9, 24.5], [22, 29.5], [30, 27], [42, 20.5], [60, 28], [74, 26.5], [89, 21.5], [103, 29], [112, 27.5],
    [122, 22.5], [134, 30], [146, 29], [158, 28], [168, 26.5], [181, 18.5], [194, 25.5], [206, 20], [224, 23],
  ], 3.4, 7);
  const hills = range(31, [[-4, 31], [20, 34], [48, 32], [76, 35.5], [104, 33], [130, 36.5], [158, 36], [186, 31], [224, 26]], 3.2, 4);

  // The far shore is a low forest with taller trees in clumps.
  const canopy = `${line(roughen(random, [
    [-4, y - 1.5], [20, y - 2], [46, y - 1.2], [70, y - 1.9], [96, y - 1], [124, y - 1.7], [150, y - 1], [176, y - 1.3], [196, y - 1.6],
  ], 1.3, 6))}V${y}H-4z`;
  let farTrees = '';
  for (let x = -3; x < 184; x += 0.7 + random() * 1.3) {
    const clump = 0.5 + 0.5 * Math.sin(x * 0.13 + 1) + 0.35 * Math.sin(x * 0.37);
    if (clump >= 0.25) farTrees += pine(random, x, y, 1.3 + clump * 1.5 + random() * 1.5);
  }

  // The near bank on the right has the tall ones.
  let nearTrees = '';
  for (const [x, height] of [
    [183, 7], [187.4, 10.5], [190, 7.5], [196.6, 14], [199.5, 9.5], [203, 17.5], [207, 12.5], [210.4, 21], [214, 15], [217.6, 24], [221, 18],
  ]) nearTrees += pine(random, x, y + 1.6 - Math.max(0, x - 176) * 0.05, height);
  let middleTrees = '';
  for (let x = 180; x < 224; x += 2.1) middleTrees += pine(random, x, y, 3 + (x - 178) * 0.2 + random() * 3);
  const bankEdge = `C172 ${y + 1.2} 175 ${y + 0.4} 180 ${y - 0.1}`;
  const bank = `M168 ${y + 2}${bankEdge}S200 ${y - 1.6} 224 ${y - 3}V${y + 5}C212 ${y + 4.6} 206 ${y + 3.4} 196 ${y + 3.2}S178 ${y + 2.7} 168 ${y + 2}z`;
  const rocks = [[163.6, 0.55], [166, 0.8], [171.5, 0.9]]
    .map(([x, r]) => `M${round(x - r * 1.3)} ${y + 2.7}q${round(r * 0.3)} ${round(-r * 1.2)} ${round(r * 1.2)} ${round(-r * 1.15)}t${round(r * 1.5)} ${round(r * 1.15)}z`)
    .join('');

  const glints = moonPath(random);
  const breeze = [[70, 41.6, 46, 0.3], [118, 43.4, 34, 0.34], [34, 45.4, 40, 0.34], [96, 47.6, 52, 0.42], [196, 46.6, 38, 0.4], [128, 49.4, 24, 0.4]]
    .map(([x, top, width, height]) => lens(x, top, width, height))
    .join('');
  const logo = logoReflection(random);
  const mirrored = (scale: number, waterline: number) => `transform="matrix(1 0 0 ${-scale} 0 ${round(waterline * (1 + scale))})"`;

  const sky = stars();
  const boatAt = 'transform="translate(139 46.4)"';

  const still = `<defs>${definitions()}</defs>`
    + `<path d="M0 ${-SKY_ABOVE}H${LAKE_WIDTH}V${y + 1}H0z" fill="${fill('sky')}"/>${sky.still}<path d="M0 ${-SKY_ABOVE}H${LAKE_WIDTH}V${y}H0z" fill="${fill('halo')}"/>${moon()}`
    + `<path d="${far.shape}" fill="${fill('far')}"/><path d="${far.lit}" fill="${fill('far-lit')}"/>`
    + `<path d="${lens(60, 33, 130, 3)}${lens(150, 34, 120, 3)}" fill="var(--mist)" filter="${fill('blur-mist')}" opacity=".7"/>`
    + `<path d="${hills.shape}" fill="${fill('hills')}"/><path d="${hills.lit}" fill="${fill('hills-lit')}"/>`
    + `<path d="${lens(96, 37.6, 190, 2.2)}" fill="var(--mist)" filter="${fill('blur-mist')}" opacity=".8"/>`
    + `<path d="${middleTrees}" fill="var(--trees-middle)"/><path d="${canopy}" fill="var(--trees-far)"/><path d="${farTrees}" fill="var(--trees-far)"/>`
    // Haze behind the logo, so its bars stand out from the mountains.
    + `<ellipse cx="28" cy="31" rx="56" ry="27" fill="${fill('calm')}"/>`
    + `<path d="${WATER}" fill="${fill('water')}"/>`
    + `<g clip-path="${fill('water-clip')}"><g filter="${fill('blur-water')}">`
    + `<path ${mirrored(0.62, y)} d="${far.shape}" fill="var(--far-low)" opacity=".4"/>`
    + `<path ${mirrored(0.7, y)} d="${hills.shape}${farTrees}" fill="var(--hills-low)" opacity=".7"/>`
    + `<path ${mirrored(0.72, y + 1.6)} d="${nearTrees}" fill="var(--near)" opacity=".62"/></g><path d="${WATER}" fill="${fill('water-glow')}"/></g>`
    + `<path d="M0 ${y + 0.1}H176" stroke="var(--rim)" stroke-width=".25" opacity=".22"/><path d="${breeze}" fill="var(--rim)" opacity=".3"/>`
    + `<path d="${bank}${rocks}" fill="var(--near)"/><path d="${nearTrees}" fill="var(--near)"/>`
    + `<path d="M168.3 ${y + 1.95}${bankEdge}" fill="none" stroke="var(--rim)" stroke-width=".3" opacity=".55"/>`
    + `<g ${boatAt}>${BOAT_SHADOW}</g>`;
  const moving = '<defs>'
    + linear('reflection', y, y + 17, [[0, 'live', 0.72], [0.35, 'live', 0.5], [0.75, 'live', 0.2], [1, 'live', 0]])
    + linear('ripple', y, y + 15, [[0, 'water-far', 0.62], [0.45, 'water', 0.6], [1, 'water', 0.35]])
    + `</defs>${sky.moving}${logo}<g fill="var(--moon)">${glints}</g><g ${boatAt}>${BOAT}</g>`;
  const drawing = (content: string) => `<svg viewBox="0 0 ${LAKE_WIDTH} ${LAKE_HEIGHT}" width="${LAKE_WIDTH}" height="${LAKE_HEIGHT}">${content}</svg>`;
  return { still: drawing(still), moving: drawing(moving) };
}
