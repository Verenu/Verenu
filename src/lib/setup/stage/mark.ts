import { reducedMotionEnabled } from '../../motion';

/**
 * The living mark: five bars that are never replaced, only given a new pose.
 * Every property is a spring, so a new pose takes over from wherever the bars are, at the speed they are moving.
 *
 * Each bar is two long rounded shapes, one clipping the other. Sliding them against each other changes the length
 * and keeps both ends perfectly round, using transforms alone.
 */
export type Pose = {
  /** mark: the logo. ready: the logo, taking a few breaths and then resting. fill: hollow logo filling with ink. listen: follows `level`. think: a small ripple. rest: five dots. caret: all five as one text cursor. */
  kind: 'mark' | 'ready' | 'fill' | 'listen' | 'think' | 'rest' | 'caret';
  /** Height of the tallest bar at full size. */
  h?: number;
  cx?: number;
  /** Stand inside this element (or at its edge, for a caret) instead of on the floor. */
  el?: Element | null;
  edge?: 'start' | 'end';
  /** Travel as one piece instead of one bar after the other. */
  whole?: boolean;
};

const SHAPE = [70, 140, 208, 120, 62].map((v) => v / 208); // from verenu-mark.svg
const BAR = 38 / 208;
const PITCH = 54 / 208;
const BASE = 40; // drawn width of a bar before scaling
const LONG = 900;
/** After this the logo holds still, so a waiting screen costs nothing. */
const BREATH_MS = 9000;

class Spring {
  v = 0;
  constructor(public x: number) {}
  to = 0;
  step(k: number, z: number, dt: number) {
    this.v += (k * (this.to - this.x) - 2 * z * Math.sqrt(k) * this.v) * dt;
    this.x += this.v * dt;
  }
  get moving() { return Math.abs(this.v) > 0.05 || Math.abs(this.to - this.x) > 0.01; }
  snap() { this.x = this.to; this.v = 0; }
}
const bar = () => ({ x: new Spring(0), up: new Spring(0), h: new Spring(0), w: new Spring(0), ink: new Spring(1) });

export class LivingMark {
  level = 0;
  progress = 0;
  readonly reduced = reducedMotionEnabled();
  private bars = Array.from({ length: 5 }, bar);
  private floor = new Spring(0);
  private pose: Pose = { kind: 'mark', h: 1 };
  private spot = { x: 0, up: 0, h: 0 };
  private heard = new Array(24).fill(0) as number[];
  private raf = 0;
  private last = 0;
  private sampled = 0;
  private started = false;
  private posedAt = 0;
  /** Each bar takes up a new pose a moment after its neighbour, so a change travels through the mark. */
  private waits = new Array(5).fill(0) as number[];
  private knocks: { bar: number; at: number; power: number }[] = [];
  private root?: HTMLElement;
  private line?: HTMLElement;

  attach(root: HTMLElement, line: HTMLElement) {
    this.root = root;
    this.line = line;
    root.classList.toggle('live', ['listen', 'think', 'caret'].includes(this.pose.kind));
    this.wake();
    return () => { cancelAnimationFrame(this.raf); this.raf = 0; this.root = undefined; };
  }
  setFloor(y: number) { this.floor.to = y; if (!this.started || this.reduced) this.floor.snap(); this.measure(); this.wake(); }
  set(pose: Pose) {
    this.root?.classList.toggle('live', ['listen', 'think', 'caret'].includes(pose.kind));
    const changed = pose.kind !== this.pose.kind;
    const jumped = changed || pose.el !== this.pose.el;
    this.pose = pose;
    if (jumped) {
      this.posedAt = performance.now();
      this.waits = this.waits.map((_, i) => this.posedAt + (pose.whole ? 0 : pose.kind === 'caret' ? (changed ? i * 18 : 0) : pose.kind === 'listen' ? Math.abs(i - 2) * 22 : i * 26));
    }
    this.measure();
    if (!this.started) { this.started = true; this.waits.fill(0); this.aim(0); this.snap(); }
    else if (this.reduced && jumped) { this.aim(0); this.snap(); this.root?.animate({ opacity: [0.2, 1] }, 200); }
    this.wake();
  }
  /** Knock one bar, as a word does when it lands. */
  kick(i: number, power = 900) { if (!this.reduced) this.bars[i].h.v += power; this.wake(); }
  /** A ripple from the first bar to the last, for something that just went right. */
  wave(strength = 1) {
    if (this.reduced) return;
    const power = strength * (this.pose.h ?? 100) * 7;
    const now = performance.now();
    for (let i = 0; i < 5; i++) this.knocks.push({ bar: i, at: now + i * 62, power: power * (0.6 + 0.4 * SHAPE[i]) });
    this.wake();
  }
  barX(i: number) { return this.bars[i].x.x; }

  private measure() {
    const r = this.pose.el?.getBoundingClientRect();
    if (!r) return;
    this.spot = this.pose.kind === 'caret'
      ? { x: this.pose.edge === 'start' ? r.left : r.right + 3, up: this.floor.to - (r.bottom - r.height * 0.1), h: r.height * 0.82 }
      : { x: r.left + r.width / 2, up: this.floor.to - (r.top + r.height / 2) - (this.pose.h ?? 0) / 2, h: 0 };
  }
  private snap() { this.floor.snap(); for (const b of this.bars) for (const s of [b.x, b.up, b.h, b.w, b.ink]) s.snap(); }

  private aim(t: number) {
    const now = performance.now();
    const { kind, h = 100, cx = innerWidth / 2, el } = this.pose;
    this.bars.forEach((b, i) => {
      if (now < this.waits[i] && !this.reduced) return;
      const side = i - 2;
      if (kind === 'caret') {
        b.x.to = this.spot.x; b.up.to = this.spot.up; b.h.to = this.spot.h; b.w.to = Math.max(2, this.spot.h * 0.085); b.ink.to = 1;
        return;
      }
      const spread = kind === 'listen' ? 1.16 : 1;
      b.x.to = (el ? this.spot.x : cx) + side * PITCH * h * spread;
      b.up.to = el ? this.spot.up : 0;
      b.w.to = BAR * h;
      b.ink.to = kind === 'fill' ? this.progress : 1;
      const full = SHAPE[i] * h;
      if (kind === 'mark' || kind === 'fill') b.h.to = full;
      else if (kind === 'ready') b.h.to = full * (1 + (now - this.posedAt < BREATH_MS ? 0.05 * Math.sin(t * 2 - Math.abs(side) * 0.7) : 0));
      else if (kind === 'rest') b.h.to = b.w.to;
      else if (kind === 'think') b.h.to = b.w.to * (1 + 1.1 * Math.max(0, Math.sin(t * 7 - i * 0.8)));
      else {
        // The newest sound is in the middle and travels outwards.
        const loud = this.heard[Math.abs(side) * 2 + (side > 0 ? 1 : 0)];
        const tall = (0.45 + 0.55 * SHAPE[i]) * h * 1.2;
        b.h.to = b.w.to + (tall - b.w.to) * Math.min(1, loud);
      }
      if (el && kind !== 'mark') b.up.to = this.spot.up + (h - b.h.to) / 2; // in the pill the bars stay centred
    });
  }

  private wake() { if (!this.raf && this.root) { this.last = 0; this.raf = requestAnimationFrame(this.frame); } }
  private frame = (now: number) => {
    this.raf = 0;
    if (!this.root) return;
    const dt = Math.min(0.034, this.last ? (now - this.last) / 1000 : 0.016);
    this.last = now;
    if (now - this.sampled > 30) { this.sampled = now; this.heard.unshift(this.level); this.heard.pop(); }
    const kind = this.pose.kind;
    this.aim(this.reduced && kind !== 'listen' ? 0 : now / 1000);
    const live = kind === 'listen' || kind === 'think';
    this.knocks = this.knocks.filter((knock) => {
      if (now < knock.at) return true;
      // Taller and a little thinner, then back, like something soft.
      this.bars[knock.bar].h.v += knock.power;
      this.bars[knock.bar].w.v -= knock.power * 0.06;
      return false;
    });
    const steps = 4;
    let moving = live || (kind === 'ready' && now - this.posedAt < BREATH_MS);
    if (this.reduced && kind !== 'listen') { this.snap(); moving = false; }
    else for (let n = 0; n < steps; n++) {
      const d = dt / steps;
      this.floor.step(150, 1, d);
      this.bars.forEach((b, i) => {
        // The middle leads and the outside follows, so the group moves like one soft thing.
        // As a cursor, or crossing the window, they stay one piece.
        const whole = kind === 'caret' || this.pose.whole;
        const lead = whole ? 1 : 1.15 - Math.abs(i - 2) * 0.17 - i * 0.02;
        const k = (kind === 'caret' ? 520 : whole ? 120 : 150) * lead;
        const z = whole ? 1 : 0.8;
        b.x.step(k, z, d); b.up.step(k, z, d); b.w.step(k, 1, d);
        b.h.step(live ? 420 : k, live ? 0.62 : whole ? 1 : 0.72, d);
        b.ink.step(90, 1, d);
      });
    }
    moving ||= this.knocks.length > 0 || now < this.waits[4] || now < this.waits[0] || this.floor.moving || this.bars.some((b) => b.x.moving || b.up.moving || b.h.moving || b.w.moving || b.ink.moving);
    this.draw();
    if (moving) this.raf = requestAnimationFrame(this.frame);
  };
  private draw() {
    if (!this.root || !this.line) return;
    this.line.style.transform = `translate3d(0,${this.floor.x}px,0)`;
    this.bars.forEach((b, i) => {
      const el = this.root!.children[i] as HTMLElement;
      const w = Math.max(1, b.w.x);
      const h = Math.max(w, b.h.x);
      const s = w / BASE;
      const local = h / s;
      el.style.transform = `translate3d(${b.x.x - w / 2}px,${this.floor.x - b.up.x - LONG * s}px,0) scale(${s})`;
      (el.children[1] as HTMLElement).style.opacity = b.ink.x < 0.005 ? '0' : '1';
      (el.children[0] as HTMLElement).style.transform = `translate3d(0,${LONG - local}px,0)`;
      (el.children[1] as HTMLElement).style.transform = `translate3d(0,${LONG - local * Math.min(1, Math.max(0, b.ink.x))}px,0)`;
    });
  }
}
