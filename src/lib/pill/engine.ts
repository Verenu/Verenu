/**
 * Draws the pill. One persistent capsule: the body and its twelve strokes are
 * painted on a canvas the size of the window, words and buttons are real
 * elements that ride on it. The loop runs only while something moves.
 */
import { createPillVisualizer, type PillVisualizer } from '../pillVisualizer';
import { pillBarHeight, pillBarSizing } from '../pillSizing';
import { cardRows, MAX_ROWS, rowTime, troubleOf, troubleText, type Row } from './card';
import { isListening, isWorking, type PillView } from './controller';
import type { PillEdge } from './edge';
import { noticeOf } from './notices';
import { bent, clockwise, createGlyphs, FIELDS, STROKES, BEND_TIME, type GlyphName, type Point } from './glyphs';
import {
  ANCHORS, BUTTONS, CANVAS_H, CANVAS_W, EDGE_GAP, LINE, RADIUS, ROW as ROW_H, TIME_W, describe, ellipsis, held, resized,
  type ButtonName, type Layout, type Tone,
} from './layout';
import { createSprings, FEELS } from './springs';

type Feel = keyof typeof FEELS;

export type PillElements = {
  stage: HTMLElement;
  /** The real box of the capsule: its hit area and its clip. */
  pill: HTMLElement;
  ink: HTMLCanvasElement;
  /** Holds words and buttons in window coordinates. */
  inner: HTMLElement;
  words: HTMLElement[];
  /** The card's rows, each with its words and its time. */
  rows: { row: HTMLElement; text: HTMLElement; time: HTMLElement }[];
  buttons: Record<ButtonName, HTMLButtonElement>;
  tones: Record<Tone | 'body' | 'line', HTMLElement>;
};

/** What the wiring needs to know about a new resting layout. */
export type PillRest = { rect: { x: number; y: number; width: number; height: number }; interactive: boolean; text: string };

const SLIDE = 10;
/** How far a sign reaches from its middle. */
const MARK = 10;
const HIDDEN = 0.04;
/** Nothing new shows until what it replaces is this faint. */
const CLEAR = 0.1;
/** Working states explain themselves after this long, or for a new user. */
const SLOW_MS = 1500;
const NOTE_MS = 1700;
/** A load expected to be quick only gets words once it is not. */
const QUICK_LOAD_MS = 1200;
const LOAD_WORDS_MS = 400;
/** The bars take on the voice color after this many updates in a row with a voice in them. */
const VOICED_UPDATES = 2;

// Indices into the spring field. Strokes sit around the glyph centre, CX and CY, and
// VEIL fades them on their own.
const X = 0, Y = STROKES, ANGLE = STROKES * 2, HALF = STROKES * 3, THICK = STROKES * 4, GLOW = STROKES * 5;
const W = STROKES * 6, H = W + 1, SHIFT = W + 2, SHOWN = W + 3, INK = W + 4;
const WORDS = 4, WORD = W + 7, BUTTON = WORD + WORDS * 3, CX = BUTTON + BUTTONS.length * 3, CY = CX + 1, VEIL = CX + 2;
/**
 * AX and AY hold the pill to its edge. FACE swaps the check for a sign, FLIP turns
 * the arrow. TURN is the angle of the whole pill: 0 lying down, a quarter turn standing up.
 */
const AX = CX + 3, AY = CX + 4, FACE = CX + 5, FLIP = CX + 6, TURN = CX + 7;
/** Each row: strength, x, y, and the strength of its words alone. */
export const ROWS = MAX_ROWS + 3;
const ROW = CX + 8, PER_ROW = 4, COUNT = ROW + ROWS * PER_ROW;

type Rgb = [number, number, number];

function parseColor(value: string): Rgb & { alpha?: number } {
  const numbers = (value.match(/-?[\d.]+(?:e-?\d+)?/g) ?? []).map(Number);
  const unit = value.startsWith('color(') ? 255 : 1;
  const rgb = [numbers[0] * unit || 0, numbers[1] * unit || 0, numbers[2] * unit || 0] as Rgb & { alpha?: number };
  rgb.alpha = numbers[3] ?? 1;
  return rgb;
}

/** Syllables inside phrases, for the preview in Settings. */
function madeUpVoice(s: number) {
  const phrase = Math.max(0, Math.min(1, 1.6 * Math.sin(s * 1.5 + 0.4) + 0.9));
  const syllable = 0.5 + 0.5 * Math.sin(s * 21 + 2.2 * Math.sin(s * 5.3));
  return phrase * (0.16 + 0.84 * syllable * (0.6 + 0.4 * Math.sin(s * 8.1 + 1)));
}

export function createPillEngine(
  el: PillElements,
  { onRest, onEdge, onHidden, explain, visualizer = createPillVisualizer() }: {
    onRest: (rest: PillRest) => void;
    /** The pill has turned to its new edge, so its window has to follow. */
    onEdge?: (animate: boolean) => void;
    onHidden?: () => void;
    /** Whether to spell out the working states from the start. */
    explain: () => boolean;
    visualizer?: PillVisualizer;
  },
) {
  const paint = el.ink.getContext('2d')!;
  const ruler = document.createElement('canvas').getContext('2d')!;
  const springs = createSprings(COUNT, FEELS);
  const { position: p, velocity: v, target: t, near, ambient, aim, snap } = springs;
  near.fill(0.012, ANGLE, HALF);
  near.fill(0.01, GLOW, W);
  near[SHOWN] = near[VEIL] = 0.006;
  near.fill(0.5, INK, WORD);
  for (let i = 0; i < WORDS; i++) near[WORD + i * 3] = 0.006;
  for (let i = 0; i < BUTTONS.length; i++) near[BUTTON + i * 3] = 0.006;
  near[AX] = near[AY] = 0.0004;
  near[FACE] = near[FLIP] = 0.006;
  near[TURN] = 0.002;
  for (let i = 0; i < ROWS; i++) near[ROW + i * PER_ROW] = near[ROW + i * PER_ROW + 3] = 0.006;

  let view: Readonly<PillView>;
  let state: PillView['state'] = 'idle';
  let edge: PillEdge = 'bottom';
  let nextEdge: PillEdge = 'bottom';
  let layout: Layout | null = null;
  let reduced = false;
  /** Reduced motion and edge changes swap what they must while it is not visible. */
  let swapping = 0;
  let slow = false;
  let noteFor: string | null = null;
  let knownContext = '';
  /** This recording has said which app it is for. */
  let appNamed = false;
  let slowTimer: ReturnType<typeof setTimeout> | undefined;
  let noteTimer: ReturnType<typeof setTimeout> | undefined;

  let ratio = 1;
  let scale = 1;
  let bar = 3;
  let pitch = 5;
  let glyphs = createGlyphs();
  let family = 'sans-serif';
  let size = 12;

  /* ---------- text, measured without touching layout ---------- */
  const measured = new Map<string, number>();
  function measure(text: string) {
    let width = measured.get(text);
    if (width === undefined) {
      ruler.font = `500 ${size}px ${family}`;
      width = Math.ceil(ruler.measureText(text).width) + 2;
      if (measured.size > 400) measured.clear();
      measured.set(text, width);
    }
    return width;
  }
  const metrics = { text: measure };

  /* ---------- colour ---------- */
  const tones = {} as Record<Tone, Rgb>;
  let body: Rgb = [255, 255, 255];
  let bodyFill = '#fff';
  let line: Rgb = [0, 0, 0];

  function readTheme() {
    const color = (name: keyof PillElements['tones']) => parseColor(getComputedStyle(el.tones[name]).color);
    body = color('body');
    bodyFill = css(body);
    const edgeColor = color('line');
    const strength = edgeColor.alpha ?? 1;
    // The hairline is painted opaque so it reads the same over any window.
    line = body.map((c, i) => c + (edgeColor[i] - c) * strength) as Rgb;
    for (const tone of ['ink', 'voice', 'danger', 'warning'] as const) tones[tone] = color(tone);
    const font = getComputedStyle(el.inner);
    if (font.fontFamily !== family || parseFloat(font.fontSize) !== size) {
      family = font.fontFamily;
      size = parseFloat(font.fontSize) || 12;
      measured.clear();
    }
    if (state === 'idle') return draw();
    layout = null;
    update();
  }
  const css = (c: ArrayLike<number>) => `rgb(${Math.round(c[0])},${Math.round(c[1])},${Math.round(c[2])})`;

  /* ---------- pixel grid ---------- */
  let gap = EDGE_GAP;
  let lead = 0;
  /** Lands the first bar's side on a device pixel. The whole-pixel pitch does the rest. */
  const onGrid = (center: number) => grid(center - lead) + lead;
  const grid = (at: number) => Math.round(at * scale) / scale;
  /** An even number of device pixels, so a centred edge lands on one. */
  const even = (size: number) => (Math.round((size * scale) / 2) * 2) / scale;
  function resize() {
    ratio = window.devicePixelRatio || 1;
    scale = view?.monitorScale ?? ratio;
    const sizing = pillBarSizing(scale, ratio);
    bar = sizing.width;
    pitch = sizing.width + sizing.gap;
    glyphs = createGlyphs(bar, pitch);
    lead = (STROKES - 1) / 2 * pitch + bar / 2;
    gap = grid(EDGE_GAP);
    const width = Math.round(CANVAS_W * ratio);
    const height = Math.round(CANVAS_H * ratio);
    if (el.ink.width !== width || el.ink.height !== height) {
      el.ink.width = width;
      el.ink.height = height;
    }
    layout = null;
    if (state === 'idle') draw();
    else update();
  }

  /* ---------- aiming ---------- */
  let voicing = false;
  let voiced = 0;
  let chasing = 0;
  /** A model is loading, for this many seconds, and how much of its finish is left to show. */
  let filling = false;
  let filled = 0;
  let bloom = 0;

  /**
   * How the capsule's sides move to its next size. What sits beside words moves
   * the same way, so a side never catches up with a sign and pushes it into them.
   */
  const pace: [x: Feel, y: Feel] = ['move', 'move'];

  function aimInk(l: Layout, ox: number, oy: number, jump: boolean) {
    const g = glyphs[l.glyph];
    const bars = l.glyph === 'row' || l.glyph === 'column' || l.glyph === 'stack';
    voicing = isListening(state) && bars;
    chasing = l.glyph === 'spokes' ? 0.95 : l.glyph === 'ring' ? 0.8 : 0;
    circling = l.glyph === 'ring' || l.glyph === 'dial';
    if (l.glyph === 'dial') {
      if (!filling) filled = 0;
      filling = true;
    } else if (filling) {
      // The model is ready: the whole circle lights up, then starts to turn from the top.
      filling = false;
      bloom = 1;
      turn = 1 / 3;
    }
    const row = l.glyph === 'row';
    const dx = row ? onGrid(ox + l.gx) : bars ? grid(ox + l.gx) : ox + l.gx;
    const dy = row ? grid(oy + l.gy) : bars ? onGrid(oy + l.gy) : oy + l.gy;
    // A sign beside words keeps its distance to them.
    aim(CX, dx, l.text ? pace[0] : 'grow');
    aim(CY, dy, l.text ? pace[1] : 'grow');
    if (jump) { snap(CX, dx); snap(CY, dy); }
    for (let i = 0; i < STROKES; i++) {
      const o = i * FIELDS;
      const feel = (['ink0', 'ink1', 'ink2', 'ink3'] as const)[i >> 2];
      aim(X + i, g[o], feel);
      aim(Y + i, g[o + 1], feel);
      // The nearest equivalent angle, so a stroke never spins to get there.
      aim(ANGLE + i, g[o + 2] + Math.PI * Math.round((p[ANGLE + i] - g[o + 2]) / Math.PI), feel);
      aim(THICK + i, g[o + 4], feel);
      if (voicing || filling) aim(HALF + i, t[HALF + i], 'voice');
      else aim(HALF + i, g[o + 3], feel);
      strength[i] = g[o + 5];
      const lit = chasing > 0 || filling;
      aim(GLOW + i, lit ? t[GLOW + i] : strength[i], lit ? 'voice' : 'glow');
      ambient[HALF + i] = voicing || filling ? 1 : 0;
      ambient[GLOW + i] = lit ? 1 : 0;
      if (jump) for (const k of [X, Y, ANGLE, THICK, HALF, GLOW]) snap(k + i, t[k + i]);
    }
  }
  const strength = new Float64Array(STROKES);

  const texts: string[] = Array(WORDS).fill('');
  let word = -1;
  let wordWaits = false;

  function aimWords(l: Layout, ox: number, oy: number, jump: boolean, roll: boolean) {
    const x = Math.round((ox + l.tx) * scale) / scale;
    const y = Math.round((oy + l.ty) * scale) / scale;
    if (word >= 0 && texts[word] !== l.text) {
      aim(WORD + word * 3, 0, 'fadeOut');
      if (roll) aim(WORD + word * 3 + 2, t[WORD + word * 3 + 2] - 7, 'move');
      word = -1;
      wordWaits = false;
    }
    if (l.text) {
      if (word < 0) {
        word = 0;
        let revive = false;
        for (let i = 0; i < WORDS; i++) {
          if (texts[i] === l.text && p[WORD + i * 3] > HIDDEN) { word = i; revive = true; break; }
          if (p[WORD + i * 3] < p[WORD + word * 3]) word = i;
        }
        if (!revive) {
          texts[word] = l.text;
          const node = el.words[word];
          node.textContent = l.text;
          wordWaits = true;
          snap(WORD + word * 3, 0);
          snap(WORD + word * 3 + 1, x + (roll || edge === 'top' || edge === 'bottom' ? 0 : edge === 'right' ? 5 : -5));
          snap(WORD + word * 3 + 2, y + (roll ? 7 : 0));
        }
        el.words[word].style.width = `${l.tw}px`;
        el.words[word].style.height = `${l.lines * LINE}px`;
        el.words[word].style.textAlign = isListening(state) && (edge === 'top' || edge === 'bottom') ? 'center' : 'left';
      }
      const o = WORD + word * 3;
      if (!wordWaits) aim(o, 1, 'fadeIn');
      aim(o + 1, x, pace[0]);
      aim(o + 2, y, pace[1]);
      if (jump) { wordWaits = false; snap(o, 1); snap(o + 1, x); snap(o + 2, y); }
    }
    if (jump) for (let i = 0; i < WORDS; i++) if (i !== word) snap(WORD + i * 3, 0);
  }

  const buttonOn = new Uint8Array(BUTTONS.length).fill(2);
  const buttonWaits = new Uint8Array(BUTTONS.length);

  function enable(i: number, on: number) {
    if (buttonOn[i] === on) return;
    buttonOn[i] = on;
    const node = el.buttons[BUTTONS[i]];
    node.disabled = !on;
    node.tabIndex = on ? 0 : -1;
    node.setAttribute('aria-hidden', String(!on));
  }

  function aimButtons(l: Layout, ox: number, oy: number, jump: boolean) {
    BUTTONS.forEach((name, i) => {
      const o = BUTTON + i * 3;
      const at = l.buttons[name];
      if (at) {
        const x = ox + at[0];
        const y = oy + at[1];
        if (jump || p[o] < HIDDEN) {
          snap(o + 1, x);
          snap(o + 2, y);
          buttonWaits[i] = jump ? 0 : 1;
        } else {
          aim(o + 1, x, pace[0]);
          aim(o + 2, y, pace[1]);
        }
        if (!buttonWaits[i]) aim(o, 1, 'fadeIn');
      } else {
        buttonWaits[i] = 0;
        aim(o, 0, 'fadeOut');
      }
      if (jump) snap(o, at ? 1 : 0);
      enable(i, at && name !== 'sign' ? 1 : 0);
    });
  }

  /* ---------- the card's rows ---------- */
  const slots = Array.from({ length: ROWS }, () => ({
    key: '', row: null as Row | null, waits: false, text: '', next: '', time: '', tone: 'ink' as Row['tone'],
  }));
  const at = (slot: number) => ROW + slot * PER_ROW;

  function setText(i: number, text: string) {
    slots[i].text = slots[i].next = text;
    el.rows[i].text.textContent = text;
    // The color belongs to the words, so it never reaches the ones that are fading out.
    el.rows[i].row.dataset.tone = slots[i].tone;
  }

  function aimRows(rows: Row[], l: Layout, ox: number, oy: number, jump: boolean) {
    const place = l.rows;
    const shown = place ? rows : [];
    // Older steps go up when a newer one arrives, whichever edge the pill is on.
    slots.forEach((slot, i) => {
      if (!slot.row || shown.some((row) => row.key === slot.key)) return;
      slot.row = null;
      slot.waits = false;
      aim(at(i), 0, 'fadeOut');
      if (place && !jump && !reduced) aim(at(i) + 2, t[at(i) + 2] - 6, 'move');
      if (jump) snap(at(i), 0);
    });
    if (!place) return;
    const x = grid(ox + place.x);
    shown.forEach((row, n) => {
      const y = grid(oy + place.y + n * ROW_H);
      const text = ellipsis(row.text, place.w - (row.took === undefined && row.since === undefined ? 0 : TIME_W), metrics.text);
      let i = slots.findIndex((slot, k) => slot.key === row.key && (slot.row || p[at(k)] > HIDDEN));
      if (i < 0) {
        i = slots.reduce((best, slot, k) => (!slot.row && (best < 0 || p[at(k)] < p[at(best)]) ? k : best), -1);
        if (i < 0) return;
        slots[i].key = row.key;
        slots[i].time = el.rows[i].time.textContent = '';
        slots[i].tone = row.tone;
        setText(i, text);
        snap(at(i), 0);
        snap(at(i) + 1, x);
        snap(at(i) + 2, y + 6);
        snap(at(i) + 3, 1);
        slots[i].waits = true;
      }
      const slot = slots[i];
      slot.row = row;
      const node = el.rows[i].row;
      node.style.width = `${place.w}px`;
      slot.tone = row.tone;
      // The words change in place, so the row and its time never blink. They can
      // change back while the old ones fade, so this looks at what is on screen.
      slot.next = text;
      if (slot.text === text || jump || slot.waits) setText(i, text);
      aim(at(i) + 3, slot.text === text ? 1 : 0, slot.text === text ? 'fadeIn' : 'fadeOut');
      if (!slot.waits) aim(at(i), 1, 'fadeIn');
      aim(at(i) + 1, x, 'move');
      aim(at(i) + 2, y, 'move');
      // With reduced motion, rows fade but never slide.
      if (jump || reduced) { snap(at(i) + 1, x); snap(at(i) + 2, y); }
      if (jump) { slot.waits = false; snap(at(i), 1); snap(at(i) + 3, 1); }
    });
  }

  /** Times count on their own, without a new layout. Returns whether any is still counting. */
  function tellTime(now: number) {
    let counting = false;
    slots.forEach((slot, i) => {
      if (!slot.row) return;
      counting ||= slot.row.since !== undefined;
      // A time belongs to its words, so it waits while those are being swapped.
      const time = slot.next === slot.text ? rowTime(slot.row, now) : slot.time;
      if (time === slot.time) return;
      slot.time = time;
      el.rows[i].time.textContent = time;
    });
    return counting;
  }

  /**
   * Lets new words and buttons in once there is room. These are conditions on
   * the springs, not timers, so an interruption can never strand one.
   */
  function openGates(now: number): boolean {
    if (!layout) return false;
    let waiting = false;
    let leaving = false;
    for (let i = 0; i < WORDS; i++) if (i !== word && p[WORD + i * 3] > CLEAR) leaving = true;
    for (let i = 0; i < BUTTONS.length; i++) if (!layout.buttons[BUTTONS[i]] && p[BUTTON + i * 3] > CLEAR) leaving = true;
    const [offX, offY] = offset();
    const left = held(p[AX], CANVAS_W, p[W], gap) - offX;
    const top = held(p[AY], CANVAS_H, p[H], gap) - offY;
    const crossing = (o: number) => Math.abs(p[o] - t[o]) > 18 || Math.abs(p[o + 1] - t[o + 1]) > 18;
    // Nothing is written where the mark or a button still has to pass.
    const passing = crossing(CX) || BUTTONS.some((_, i) => p[BUTTON + i * 3] > CLEAR && crossing(BUTTON + i * 3 + 1));
    const inside = (y: number, h: number) => y > top - 6 && y + h < top + p[H] + 6;
    for (let i = 0; i < ROWS; i++) {
      const slot = slots[i];
      const o = at(i);
      if (slot.next !== slot.text) {
        waiting = true;
        if (p[o + 3] < CLEAR) { setText(i, slot.next); aim(o + 3, 1, 'fadeIn'); }
      }
      if (!slot.waits) continue;
      // Not over words that are still on their way out of the same place.
      const taken = leaving || passing || slots.some((_, k) => k !== i && p[at(k)] > CLEAR && Math.abs(p[at(k) + 2] - t[o + 2]) < ROW_H - 4);
      if (now < (slot.row?.notBefore ?? 0) || taken || p[W] < layout.w - 40 || !inside(t[o + 2], ROW_H)) waiting = true;
      else { slot.waits = false; aim(o, 1, 'fadeIn'); }
    }
    const rowsLeaving = !layout.rows && slots.some((_, i) => p[at(i)] > CLEAR);
    leaving ||= rowsLeaving;
    if (wordWaits) {
      const at = t[WORD + word * 3 + 1];
      const fits = at > left - 20 && at + layout.tw < left + p[W] + 20 && p[H] > layout.h - 14;
      // The mark comes to rest just beside them, so its last few pixels count too.
      const tall = layout.lines * LINE / 2;
      const touching = Math.abs(p[CX] - at - layout.tw / 2) < layout.tw / 2 + MARK &&
        Math.abs(p[CY] - t[WORD + word * 3 + 2] - tall) < tall + MARK;
      if (leaving || passing || touching || !fits) waiting = true;
      else { wordWaits = false; aim(WORD + word * 3, 1, 'fadeIn'); }
    }
    for (let i = 0; i < BUTTONS.length; i++) {
      if (!buttonWaits[i]) continue;
      const o = BUTTON + i * 3;
      const fits = p[o + 1] > left - 1 && p[o + 1] + 24 < left + p[W] + 1 &&
        p[o + 2] > top - 1 && p[o + 2] + 24 < top + p[H] + 1;
      if (leaving || wordWaits || !fits) waiting = true;
      else { buttonWaits[i] = 0; aim(o, 1, 'fadeIn'); }
    }
    return waiting;
  }

  function note(): string {
    return isListening(state) && !view.demo ? noteFor ?? '' : '';
  }

  function tone(): Tone {
    if (isListening(state)) {
      // The sign has the color of the trouble. The voice stays plain.
      if (view.audio === 'muted') return state === 'handsfree' ? 'ink' : 'danger';
      return view.audio === 'healthy' || voiced >= VOICED_UPDATES ? 'voice' : 'ink';
    }
    return noticeOf(view)?.tone ?? 'ink';
  }

  const LOADING = { speech: 'Loading speech model', cleanup: 'Loading cleanup model' } as const;
  const LABELS = { transcribing: 'Transcribing', cleaning: 'Cleaning up', pasting: 'Pasting' } as const;

  let wasWorking = false;
  let interactive = false;

  /** `markFaded` means the old mark has just faded out inside a capsule that stays. */
  function update(markFaded = false) {
    if (!view) return;
    if (state === 'idle') return leave();
    if (swapping) return wake();
    let from: Layout | null = null;
    const leaves = edge;
    if (nextEdge !== edge) {
      const visible = p[SHOWN] > HIDDEN;
      if (visible && reduced) {
        swapping = SHOWN;
        aim(SHOWN, 0, 'leave');
        return wake();
      }
      if (visible) from = layout;
      turnTo(nextEdge, visible);
    }
    const card: ReturnType<typeof cardRows> = view.open ? cardRows(view, view.all) : { rows: [], more: false };
    const trouble = troubleOf(view);
    const notice = noticeOf(view);

    const label = state === 'muted' ? (view.open ? view.message : '')
      : state === 'loading_model' ? (slow ? LOADING[view.loading] : '')
      : isWorking(state) && (slow || explain()) ? LABELS[state as keyof typeof LABELS] : '';
    const wanted = describe({
      edge, state, note: note(), app: view.app, label, trouble,
      notice: notice && { ...notice, detail: view.open ? notice.detail : '' },
      rows: card.rows.length, more: card.more, tone: tone(),
    }, metrics);
    const next = resized(wanted, edge, even(wanted.w), even(wanted.h));
    if (next.detail.length) card.rows = next.detail.map((text, i) => ({ key: `detail${i}`, text, tone: 'muted' }));
    const entering = p[SHOWN] < HIDDEN;
    const live = Object.keys(next.buttons).some((name) => name !== 'sign');
    const same = layout && live === interactive && JSON.stringify(layout) === JSON.stringify(next);
    if (same && t[SHOWN] === 1) {
      if (next.rows) aimRows(card.rows, next, home(0), home(1), false);
      return wake();
    }
    const moved = !layout || layout.w !== next.w || layout.h !== next.h || layout.glyph !== next.glyph || layout.text !== next.text || layout.rows?.n !== next.rows?.n;
    // The capsule stays if only the mark inside it changes.
    const markOnly = layout && layout.w === next.w && layout.h === next.h && layout.text === next.text;
    if (reduced && !entering && moved && !(markOnly && (markFaded || layout!.glyph === next.glyph))) {
      swapping = markOnly ? VEIL : SHOWN;
      aim(swapping, 0, 'fadeOut');
      return wake();
    }
    layout = next;
    if (from && (isUpright(leaves) === isUpright(edge) || !rotate(from, next))) clearWords();
    recount(() => { frame.w = next.w; frame.h = next.h; });
    const ox = home(0);
    const oy = home(1);
    const jump = entering || reduced;
    if (entering) snap(VEIL, 1);
    else aim(VEIL, 1, 'enter');
    const dw = next.w - p[W];
    const dh = next.h - p[H];
    // When one side opens while the other closes, the closing one goes first.
    const turn = dw * dh < 0;
    const side = (d: number): Feel => d < 0 ? (turn ? 'fold' : 'shrink') : turn ? 'open' : 'grow';
    pace[0] = Math.abs(dw) < 0.5 ? 'move' : side(dw);
    pace[1] = Math.abs(dh) < 0.5 ? 'move' : side(dh);
    const roll = !entering && !reduced && wasWorking && isWorking(state);
    wasWorking = isWorking(state);
    aimInk(next, ox, oy, jump);
    aimWords(next, ox, oy, jump, roll);
    aimButtons(next, ox, oy, jump);
    aimRows(card.rows, next, ox, oy, entering);
    if (next.face !== 'check') el.stage.dataset.sign = next.face;
    aim(FACE, next.face === 'check' ? 0 : 1, next.face === 'check' ? 'fadeIn' : 'flip');
    // The arrow points the way the card would grow, or back.
    aim(FLIP, view.all === (edge === 'bottom') ? 1 : 0, 'flip');
    if (jump) { snap(FACE, t[FACE]); snap(FLIP, t[FLIP]); }
    for (let i = 0; i < 3; i++) {
      aim(INK + i, tones[next.tone][i], 'tint');
      if (jump) snap(INK + i, t[INK + i]);
    }
    if (reduced) {
      snap(W, next.w);
      snap(H, next.h);
      snap(SHIFT, 0);
    } else {
      if (entering) seed(next);
      aim(W, next.w, side(dw));
      aim(H, next.h, side(dh));
      aim(SHIFT, 0, 'grow');
    }
    aim(SHOWN, 1, 'enter');
    interactive = live;
    el.pill.classList.toggle('live', interactive);
    el.stage.dataset.state = state;
    onRest({ rect: { x: ox, y: oy, width: next.w, height: next.h }, interactive, text: state === 'muted' ? view.message : state === 'unmuted' ? 'Unmuted' : notice ? [notice.text, notice.detail].filter(Boolean).join('. ') : troubleText(trouble) || next.text.replace(/\n/g, ' ') });
    wake();
  }

  /** The middle of a box of this size, held where the pill is between the edges. */
  const middle = (axis: number, room: number, size: number) => held(p[axis], room, size, gap) + size / 2;

  /** Where the capsule's top left corner belongs. */
  const home = (axis: 0 | 1) => axis ? held(ANCHORS[edge][1], CANVAS_H, layout!.h, gap) : held(ANCHORS[edge][0], CANVAS_W, layout!.w, gap);

  /** The size the capsule is heading for, which its contents are laid out in. */
  const frame = { w: 48, h: 16 };
  /** How far that frame still is from its edge. Everything in it travels along. */
  const offsetOut: [number, number] = [0, 0];
  function offset() {
    offsetOut[0] = (p[AX] - ANCHORS[edge][0]) * (CANVAS_W - gap * 2 - frame.w);
    offsetOut[1] = (p[AY] - ANCHORS[edge][1]) * (CANVAS_H - gap * 2 - frame.h);
    return offsetOut;
  }
  /** Changes what positions are counted from, without moving anything on screen. */
  function recount(change: () => void) {
    const [fromX, fromY] = offset();
    change();
    const [toX, toY] = offset();
    const dx = fromX - toX;
    const dy = fromY - toY;
    if (!dx && !dy) return;
    p[CX] += dx;
    p[CY] += dy;
    for (let o = WORD; o < CX; o += 3) { p[o + 1] += dx; p[o + 2] += dy; }
    for (let i = 0; i < ROWS; i++) { p[at(i) + 1] += dx; p[at(i) + 2] += dy; }
  }

  const isUpright = (at: PillEdge) => at === 'left' || at === 'right';
  /** How far the pill still has to rotate until it lies the way its layout is written. */
  const tilt = () => p[TURN] - t[TURN];
  /** What a tilted capsule takes up along each axis. */
  const span = (w: number, h: number, share: number) => Math.min(w, h) + Math.abs(share) * (w - Math.min(w, h));

  /**
   * Between a lying and a standing edge, the whole pill rotates like one object.
   * The new layout is the old one a quarter turn on, so everything is counted from
   * the turned axes, at the same place on screen, and TURN takes it from there.
   * Words stay level, so a pill with words changes its shape instead. Returns
   * whether it rotates.
   */
  function rotate(from: Layout, to: Layout) {
    if (from.w !== to.h || from.h !== to.w || from.text || to.text || from.rows || to.rows) return false;
    // A card that is still folding up has a shape of its own.
    if (Math.abs(p[W] - from.w) > 6 || Math.abs(p[H] - from.h) > 6) return false;
    const way = isUpright(edge) ? 1 : -1;
    const [offX, offY] = offset();
    const x0 = middle(AX, CANVAS_W, frame.w) - offX;
    const y0 = middle(AY, CANVAS_H, frame.h) - offY;
    frame.w = to.w;
    frame.h = to.h;
    const [toX, toY] = offset();
    const x1 = middle(AX, CANVAS_W, frame.w) - toX;
    const y1 = middle(AY, CANVAS_H, frame.h) - toY;
    const quarter = (x: number, y: number, half = 0, fromX = x0, fromY = y0, atX = x1, atY = y1) => {
      const dx = p[x] + half - fromX;
      const dy = p[y] + half - fromY;
      p[x] = atX - way * dy - half;
      p[y] = atY + way * dx - half;
      const speed = v[x];
      v[x] = -way * v[y];
      v[y] = way * speed;
    };
    quarter(CX, CY);
    for (let i = 0; i < BUTTONS.length; i++) quarter(BUTTON + i * 3 + 1, BUTTON + i * 3 + 2, 12);
    for (let i = 0; i < STROKES; i++) {
      quarter(X + i, Y + i, 0, 0, 0, 0, 0);
      p[ANGLE + i] += way * Math.PI / 2;
    }
    for (const field of [p, v]) [field[W], field[H]] = [field[H], field[W]];
    p[TURN] -= way * Math.PI / 2;
    return true;
  }

  /** Words come back once everything is in its new place, so nothing slides across them. */
  function clearWords() {
    if (word >= 0) aim(WORD + word * 3, 0, 'fadeOut');
    texts.fill('');
    word = -1;
    wordWaits = false;
    slots.forEach((slot, i) => {
      slot.row = null;
      slot.key = '';
      slot.waits = false;
      aim(at(i), 0, 'fadeOut');
    });
  }

  function turnTo(next: PillEdge, visible: boolean) {
    recount(() => { edge = next; });
    aim(AX, ANCHORS[edge][0], 'fly');
    aim(AY, ANCHORS[edge][1], 'fly');
    if (!visible) {
      snap(AX, t[AX]);
      snap(AY, t[AY]);
    }
    const left = tilt();
    aim(TURN, isUpright(edge) ? Math.PI / 2 : 0, 'fly');
    p[TURN] = visible ? t[TURN] + left : t[TURN];
    if (!visible) v[TURN] = 0;
    // It leaves the pointer behind, so nobody points at it any more.
    if (visible || swapped) view = { ...view, open: false };
    if (visible || swapped) onEdge?.(visible);
    swapped = false;
    layout = null;
  }
  /** The pill faded out only to come back on another edge. */
  let swapped = false;

  /** Starts as a small drop on the edge side that opens inward. */
  function seed(l: Layout) {
    const side = edge === 'left' || edge === 'right';
    snap(W, side ? 16 : Math.min(48, l.w));
    snap(H, side ? Math.min(48, l.h) : 16);
    snap(SHIFT, SLIDE);
    for (let i = 0; i < STROKES; i++) {
      p[X + i] = t[X + i] * 0.45;
      p[Y + i] = t[Y + i] * 0.45;
      p[GLOW + i] = 0;
      if (!voicing) p[HALF + i] = 0;
    }
    if (word >= 0) { p[WORD + word * 3] = 0; aim(WORD + word * 3, 0, 'fadeOut'); wordWaits = true; }
    for (let i = 0; i < BUTTONS.length; i++) {
      p[BUTTON + i * 3] = 0;
      if (buttonOn[i]) { aim(BUTTON + i * 3, 0, 'fadeOut'); buttonWaits[i] = 1; }
    }
  }

  function leave() {
    swapping = 0;
    if (interactive || t[SHOWN] !== 0 || layout) {
      const rect = { x: held(ANCHORS[edge][0], CANVAS_W, 0, gap), y: held(ANCHORS[edge][1], CANVAS_H, 0, gap), width: 0, height: 0 };
      layout = null;
      interactive = false;
      aim(SHOWN, 0, 'leave');
      if (!reduced) {
        aim(SHIFT, SLIDE, 'leave');
        // A card folds up on its way out instead of fading at full size.
        if (t[W] > 90) aim(W, 60, 'fold');
        if (t[H] > 90) aim(H, 60, 'fold');
      }
      wordWaits = false;
      buttonWaits.fill(0);
      if (word >= 0) aim(WORD + word * 3, 0, 'fadeOut');
      word = -1;
      BUTTONS.forEach((_, i) => { aim(BUTTON + i * 3, 0, 'fadeOut'); enable(i, 0); });
      slots.forEach((slot, i) => { slot.row = null; slot.waits = false; aim(at(i), 0, 'fadeOut'); });
      el.pill.classList.remove('live');
      el.stage.dataset.state = 'idle';
      wasWorking = false;
      onRest({ rect, interactive: false, text: '' });
    }
    wake();
  }

  /* ---------- signals that move the strokes ---------- */
  /** The strokes make up a circle, also while it fades away. */
  let circling = false;
  /** How much they bend for it, from 0 to 1. */
  let circle = 0;
  let turn = 0;
  let spoken = 0;
  function sampleVoice(now: number, dt: number) {
    spoken += dt;
    const heights = view.demo ? null : visualizer.step(now);
    const dim = (view.audio === 'starting' && voiced < VOICED_UPDATES) || (view.audio === 'unheard' && !view.trouble) ? 0.5 : 1;
    for (let i = 0; i < STROKES; i++) {
      const height = heights ? heights[i]
        : 3 + 13 * Math.max(0, madeUpVoice(spoken - Math.abs(i - 5.5) * 0.045)) * (1 - Math.abs(i - 5.5) * 0.05);
      t[HALF + i] = Math.max(0, (pillBarHeight(height, scale, bar) - bar) / 2);
      if (!chasing) t[GLOW + i] = strength[i] * (view.demo ? 1 : dim);
    }
  }
  /** Light runs round the strokes. Nothing rotates. */
  function sampleWork(dt: number) {
    turn += dt / (reduced ? 1.8 : chasing);
    bloom = Math.max(0, bloom - dt / 0.4);
    for (let i = 0; i < STROKES; i++) {
      const f = (turn + i / STROKES) % 1;
      t[GLOW + i] = Math.max(0.24 + 0.76 * f * f, bloom);
    }
  }
  /**
   * Dots light up clockwise and join into an arc. The pace comes from the last
   * load and keeps slowing, so the last dot waits for the model itself.
   */
  function sampleLoad(dt: number) {
    filled += dt;
    const reach = (STROKES - 0.6) * (1 - Math.exp((-2000 * filled) / view.loadMs));
    const breath = reduced ? 0 : 0.16 * (1 - Math.cos(filled * 4.6));
    for (let i = 0; i < STROKES; i++) {
      const part = Math.max(0, Math.min(1, reach - clockwise(i)));
      const on = part * part * (3 - 2 * part);
      const next = clockwise(i) === Math.floor(reach) ? breath : 0;
      t[GLOW + i] = Math.min(1, 0.28 + 0.72 * on + next);
      t[HALF + i] = reduced ? glyphs.ring[i * FIELDS + 3] : glyphs.ring[i * FIELDS + 3] * on;
    }
  }

  /* ---------- painting ---------- */
  /** The capsule on the canvas. `x` and `y` are its corner before it is tilted by `angle`. */
  const pose = { x: 0, y: 0, w: 4, h: 4, sx: 0, sy: 0, angle: 0, cos: 1, sin: 0, px: 0, py: 0, dx: 0, dy: 0 };
  function settle() {
    pose.w = Math.max(4, p[W]);
    pose.h = Math.max(4, p[H]);
    [pose.sx, pose.sy] = shift();
    pose.x = held(p[AX], CANVAS_W, pose.w, gap) + pose.sx;
    pose.y = held(p[AY], CANVAS_H, pose.h, gap) + pose.sy;
    pose.angle = tilt();
    pose.cos = Math.cos(pose.angle);
    pose.sin = Math.sin(pose.angle);
    // It rotates around its middle, and stays inside the edges while it does.
    pose.px = middle(AX, CANVAS_W, frame.w) + pose.sx;
    pose.py = middle(AY, CANVAS_H, frame.h) + pose.sy;
    pose.dx = middle(AX, CANVAS_W, span(frame.w, frame.h, pose.cos)) + pose.sx;
    pose.dy = middle(AY, CANVAS_H, span(frame.h, frame.w, pose.cos)) + pose.sy;
  }
  function capsule(x: number, y: number, w: number, h: number, r: number) {
    paint.beginPath();
    paint.roundRect(x, y, w, h, Math.max(0, r));
  }

  function draw() {
    const shown = p[SHOWN];
    paint.setTransform(ratio, 0, 0, ratio, 0, 0);
    paint.clearRect(0, 0, CANVAS_W, CANVAS_H);
    if (shown <= 0) return;
    settle();
    const { x, y, w, h, sx, sy, angle } = pose;
    const [offX, offY] = offset();
    if (angle) {
      paint.translate(pose.dx, pose.dy);
      paint.rotate(angle);
      paint.translate(-pose.px, -pose.py);
    }
    const r = Math.min(RADIUS, w / 2, h / 2);
    paint.fillStyle = bodyFill;
    capsule(x, y, w, h, r);
    paint.fill();
    paint.save();
    paint.clip();
    paint.lineCap = paint.lineJoin = 'round';
    const cx = within(p[CX] + offX, x - sx, w) + sx;
    const cy = within(p[CY] + offY, y - sy, h) + sy;
    const glowOf = (i: number) => Math.max(0, Math.min(1, p[GLOW + i])) * p[VEIL];
    const stroke = (points: readonly Point[], glow: number, alpha = 1) => {
      // Mixed with the body instead of see-through, so touching ends never show.
      paint.strokeStyle = `rgb(${mixed(0, glow)},${mixed(1, glow)},${mixed(2, glow)})`;
      paint.globalAlpha = alpha;
      paint.beginPath();
      points.forEach(([x, y], at) => {
        const [fromX, fromY] = points[at - 1] ?? [x, y];
        // On a Mac, WebKit joins plain lines of one style and drops their round ends. With a
        // point halfway this is no plain line.
        if (at) paint.lineTo(cx + (fromX + x) / 2, cy + (fromY + y) / 2);
        paint[at ? 'lineTo' : 'moveTo'](cx + x, cy + y);
      });
      paint.stroke();
    };
    for (let i = 0; i < STROKES; i++) {
      const glow = glowOf(i);
      if (glow < 0.02) continue;
      const half = Math.max(0.02, p[HALF + i]);
      const x = p[X + i], y = p[Y + i], angle = p[ANGLE + i];
      paint.lineWidth = Math.max(0.5, p[THICK + i]);
      if (circle > 0) {
        const { points, light, flow } = bent(i, x, y, angle, half, circle, glowOf);
        stroke(points, glow);
        if (flow > 0) light.forEach((glow, bit) => stroke(points.slice(bit, bit + 2), glow, flow));
        paint.globalAlpha = 1;
      } else {
        const dx = Math.cos(angle) * half, dy = Math.sin(angle) * half;
        stroke([[x - dx, y - dy], [x + dx, y + dy]], glow);
      }
    }
    paint.restore();
    const hair = Math.max(1, Math.round(scale)) / scale;
    paint.strokeStyle = css(line);
    paint.lineWidth = hair;
    capsule(x + hair / 2, y + hair / 2, w - hair, h - hair, r - hair / 2);
    paint.stroke();
  }
  /** Keeps the glyph's centre inside the body while the body catches up with it. */
  function within(center: number, start: number, size: number) {
    const inset = Math.min(16, size / 2);
    return Math.max(start + inset, Math.min(start + size - inset, center));
  }
  const mixed = (c: number, glow: number) => Math.round(body[c] + (p[INK + c] - body[c]) * glow);

  const shiftOut: [number, number] = [0, 0];
  function shift() {
    shiftOut[0] = (p[AX] * 2 - 1) * p[SHIFT];
    shiftOut[1] = (p[AY] * 2 - 1) * p[SHIFT];
    return shiftOut;
  }

  const last = new Float64Array(COUNT).fill(NaN);
  let lastBox = '';
  let lastInner = '';
  function place() {
    settle();
    const { x, y, w, h, sx, sy, angle, cos, sin, px, py, dx, dy } = pose;
    const [offX, offY] = offset();
    const box = angle
      ? `translate(${(dx + cos * (x - px) - sin * (y - py)).toFixed(2)}px,${(dy + sin * (x - px) + cos * (y - py)).toFixed(2)}px) rotate(${angle.toFixed(4)}rad)`
      : `translate(${x.toFixed(2)}px,${y.toFixed(2)}px)`;
    const inner = `translate(${(sx + offX - x).toFixed(2)}px,${(sy + offY - y).toFixed(2)}px)`;
    if (box !== lastBox) { lastBox = box; el.pill.style.transform = box; }
    if (inner !== lastInner) { lastInner = inner; el.inner.style.transform = inner; }
    if (last[W] !== w) { last[W] = w; el.pill.style.width = `${w.toFixed(2)}px`; }
    if (last[H] !== h) { last[H] = h; el.pill.style.height = `${h.toFixed(2)}px`; }
    if (last[SHOWN] !== p[SHOWN]) { last[SHOWN] = p[SHOWN]; el.stage.style.opacity = p[SHOWN].toFixed(3); }
    for (let i = 0; i < WORDS; i++) placeLayer(WORD + i * 3, el.words[i], 0);
    for (let i = 0; i < BUTTONS.length; i++) placeLayer(BUTTON + i * 3, el.buttons[BUTTONS[i]], reduced ? 0 : 0.12);
    for (let i = 0; i < ROWS; i++) {
      placeLayer(at(i), el.rows[i].row, 0);
      const o = at(i) + 3;
      if (last[o] !== p[o]) { last[o] = p[o]; el.rows[i].text.style.opacity = p[o].toFixed(3); }
    }
    if (last[TURN] !== angle) { last[TURN] = angle; el.stage.style.setProperty('--level', `${(-angle).toFixed(4)}rad`); }
    if (last[FACE] !== p[FACE]) { last[FACE] = p[FACE]; el.stage.style.setProperty('--face', p[FACE].toFixed(3)); }
    if (last[FLIP] !== p[FLIP]) { last[FLIP] = p[FLIP]; el.stage.style.setProperty('--flip', p[FLIP].toFixed(3)); }
    draw();
  }
  function placeLayer(o: number, node: HTMLElement, shrink: number) {
    const faded = last[o] !== p[o];
    if (faded) { last[o] = p[o]; node.style.opacity = p[o].toFixed(3); }
    if ((faded && shrink) || last[o + 1] !== p[o + 1] || last[o + 2] !== p[o + 2]) {
      last[o + 1] = p[o + 1];
      last[o + 2] = p[o + 2];
      const grown = shrink ? ` scale(${(1 - shrink * (1 - p[o])).toFixed(3)})` : '';
      node.style.transform = `translate(${p[o + 1].toFixed(2)}px,${p[o + 2].toFixed(2)}px)${grown}`;
    }
  }

  /* ---------- the loop ---------- */
  let raf = 0;
  let countTimer: ReturnType<typeof setTimeout> | undefined;
  let before = -1;
  const stats = { frames: 0, longest: 0, late: 0 };
  function wake() {
    if (raf) return;
    clearTimeout(countTimer);
    before = -1;
    raf = requestAnimationFrame(tick);
  }
  function tick(now: number) {
    const passed = before < 0 ? 0 : now - before;
    before = now;
    if (passed) {
      stats.frames++;
      if (passed > stats.longest) stats.longest = passed;
      if (passed > 25) stats.late++;
    }
    const dt = passed ? Math.min(passed, 50) / 1000 : 0.008;
    if (voicing) sampleVoice(now, dt);
    // The ring follows the clock, also when a busy computer drops frames.
    else if (filling) sampleLoad(passed / 1000);
    else if (chasing) sampleWork(dt);
    const waiting = state !== 'idle' && !swapping && openGates(now);
    const still = springs.advance(dt);
    circle = Math.max(0, Math.min(1, circle + (circling ? dt : -dt) / BEND_TIME));
    const counting = tellTime(now);
    if (swapping && p[swapping] < HIDDEN) {
      const markFaded = swapping === VEIL;
      snap(swapping, 0);
      swapping = 0;
      if (!markFaded) layout = null;
      swapped = !markFaded && nextEdge !== edge;
      update(markFaded);
    }
    place();
    if (still && !waiting && state === 'idle' && !swapping) {
      raf = 0;
      voicing = false;
      filling = false;
      chasing = 0;
      onHidden?.();
      return;
    }
    const alive = !still || waiting || swapping || voicing || filling || chasing > 0 || circle !== (circling ? 1 : 0);
    raf = alive ? requestAnimationFrame(tick) : 0;
    // Nothing moves, so the time alone needs only as many frames as it has digits.
    if (!alive && counting) countTimer = setTimeout(wake, 100);
  }

  function stopTimers() {
    clearTimeout(slowTimer);
    clearTimeout(noteTimer);
  }

  const motion = window.matchMedia('(prefers-reduced-motion: reduce)');
  const onMotion = () => {
    reduced = motion.matches;
    el.stage.classList.toggle('reduced', reduced);
    layout = null;
    if (state !== 'idle') update();
  };
  let dprQuery: MediaQueryList | undefined;
  const watchRatio = () => {
    dprQuery?.removeEventListener('change', watchRatio);
    dprQuery = window.matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`);
    dprQuery.addEventListener('change', watchRatio);
    resize();
  };
  motion.addEventListener('change', onMotion);

  snap(W, 48);
  snap(H, SHORT_START);
  snap(SHIFT, SLIDE);
  snap(AX, ANCHORS[edge][0]);
  snap(AY, ANCHORS[edge][1]);
  BUTTONS.forEach((_, i) => enable(i, 0));
  onMotion();

  return {
    stats,
    /** For the test that holds the native pill to this one. */
    springs,
    get resting() { return raf === 0; },
    /** Applies the newest view. Call it as often as it changes. */
    show(next: Readonly<PillView>) {
      const from = state;
      const first = !view;
      const rescaled = !first && scale !== (next.monitorScale ?? ratio);
      view = next;
      state = next.state;
      nextEdge = next.edge;
      if (first) watchRatio();
      if (rescaled) resize();
      if (state !== from) {
        stopTimers();
        // Once there are words they stay, so the capsule does not shrink between steps.
        slow = slow && isWorking(state);
        if (!isListening(state)) { noteFor = null; appNamed = false; }
        if (isWorking(state) && !slow) {
          const wait = state !== 'loading_model' ? SLOW_MS : view.loadMs < QUICK_LOAD_MS ? QUICK_LOAD_MS : LOAD_WORDS_MS;
          slowTimer = setTimeout(() => { slow = true; update(); }, wait);
        }
      }
      // Only news gets words: a context that differs from the last dictation's.
      // An app that starts to record always is.
      if (isListening(state) && !next.demo && next.context && (next.app ? !appNamed : next.context !== knownContext)) {
        if (next.app) appNamed = true;
        else knownContext = next.context;
        if (next.app || next.context !== 'Everywhere') {
          noteFor = next.context;
          clearTimeout(noteTimer);
          noteTimer = setTimeout(() => { noteFor = null; update(); }, NOTE_MS);
        }
      }
      update();
    },
    /** A new dictation: forgets the last room and voice. The pill may not be visible yet. */
    listen() {
      visualizer.reset();
      voiced = 0;
    },
    /** One loudness value per 10 ms, and whether the speech detector hears a voice. */
    hear(levels: ArrayLike<number>, voice?: boolean) {
      visualizer.pushEnvelope(levels, voice);
      if (voiced >= VOICED_UPDATES) return;
      voiced = voice ? voiced + 1 : 0;
      if (voiced === VOICED_UPDATES && isListening(state)) update();
    },
    readTheme,
    remeasure() { measured.clear(); family = ''; readTheme(); },
    destroy() {
      stopTimers();
      clearTimeout(countTimer);
      cancelAnimationFrame(raf);
      motion.removeEventListener('change', onMotion);
      dprQuery?.removeEventListener('change', watchRatio);
    },
  };
}
const SHORT_START = 16;
