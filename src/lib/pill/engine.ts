/**
 * Draws the pill. One persistent capsule: the body and its twelve strokes are
 * painted on a canvas the size of the window, words and buttons are real
 * elements that ride on it. The loop runs only while something moves.
 */
import { createPillVisualizer, type PillVisualizer } from '../pillVisualizer';
import { pillBarHeight, pillBarSizing } from '../pillSizing';
import { isListening, isWorking, type PillView } from './controller';
import type { PillEdge } from './edge';
import { clockwise, createGlyphs, FIELDS, STROKES, type GlyphName } from './glyphs';
import {
  BUTTONS, CANVAS_H, CANVAS_W, EDGE_GAP, LINE, RADIUS, describe, originX, originY,
  type ButtonName, type Layout, type Tone,
} from './layout';
import { createSprings } from './springs';

export type PillElements = {
  stage: HTMLElement;
  /** The real box of the capsule: its hit area and its clip. */
  pill: HTMLElement;
  ink: HTMLCanvasElement;
  /** Holds words and buttons in window coordinates. */
  inner: HTMLElement;
  words: HTMLElement[];
  buttons: Record<ButtonName, HTMLButtonElement>;
  tones: Record<Tone | 'body' | 'line', HTMLElement>;
};

/** What the wiring needs to know about a new resting layout. */
export type PillRest = { rect: { x: number; y: number; width: number; height: number }; interactive: boolean; text: string };

const SLIDE = 10;
const HIDDEN = 0.04;
/** Nothing new shows until what it replaces is this faint. */
const CLEAR = 0.1;
/** Working states explain themselves after this long, or for a new user. */
const SLOW_MS = 1500;
const NOTE_MS = 1700;
/** A load expected to be quick only gets words once it is not. */
const QUICK_LOAD_MS = 1200;
const LOAD_WORDS_MS = 400;

// Indices into the spring field. Strokes sit around the glyph centre, CX and CY, and
// VEIL fades them on their own.
const X = 0, Y = STROKES, ANGLE = STROKES * 2, HALF = STROKES * 3, THICK = STROKES * 4, GLOW = STROKES * 5;
const W = STROKES * 6, H = W + 1, SHIFT = W + 2, SHOWN = W + 3, INK = W + 4, RIM = W + 7;
const WORDS = 4, WORD = W + 10, BUTTON = WORD + WORDS * 3, CX = BUTTON + BUTTONS.length * 3, CY = CX + 1, VEIL = CX + 2, COUNT = CX + 3;

const FEELS = {
  grow: [18.5, 0.82], shrink: [23, 0.9], fold: [33, 0.92], open: [15.5, 0.84],
  ink0: [28, 0.84], ink1: [26, 0.84], ink2: [24, 0.84], ink3: [22, 0.84],
  voice: [85, 1], glow: [30, 1], enter: [40, 1], leave: [46, 1],
  fadeIn: [28, 1], fadeOut: [70, 1], move: [26, 0.9], tint: [26, 1],
} as const;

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
  { onRest, onHidden, explain, visualizer = createPillVisualizer() }: {
    onRest: (rest: PillRest) => void;
    onHidden?: () => void;
    /** Whether to spell out the working states from the start. */
    explain: () => boolean;
    visualizer?: PillVisualizer;
  },
) {
  const paint = el.ink.getContext('2d')!;
  const ruler = document.createElement('canvas').getContext('2d')!;
  const springs = createSprings(COUNT, FEELS);
  const { position: p, target: t, near, ambient, aim, snap } = springs;
  near.fill(0.012, ANGLE, HALF);
  near.fill(0.01, GLOW, W);
  near[SHOWN] = near[VEIL] = 0.006;
  near.fill(0.5, INK, WORD);
  for (let i = 0; i < WORDS; i++) near[WORD + i * 3] = 0.006;
  for (let i = 0; i < BUTTONS.length; i++) near[BUTTON + i * 3] = 0.006;

  let view: Readonly<PillView>;
  let state: PillView['state'] = 'idle';
  let edge: PillEdge = 'bottom';
  let nextEdge: PillEdge = 'bottom';
  let layout: Layout | null = null;
  let reduced = false;
  /** Reduced motion and edge changes swap what they must while it is not visible. */
  let swapping = 0;
  let pointed = false;
  let details = false;
  let slow = false;
  let noteFor: string | null = null;
  let knownContext = '';
  let slowTimer: ReturnType<typeof setTimeout> | undefined;
  let noteTimer: ReturnType<typeof setTimeout> | undefined;
  let detailsTimer: ReturnType<typeof setTimeout> | undefined;

  let ratio = 1;
  let scale = 1;
  let bar = 3;
  let pitch = 5;
  let glyphs = createGlyphs();
  let family = 'sans-serif';
  let size = 12;

  /* ---------- text, measured without touching layout ---------- */
  const measured = new Map<string, number>();
  function measure(text: string, weight = 500) {
    const key = weight + text;
    let width = measured.get(key);
    if (width === undefined) {
      ruler.font = `${weight} ${size}px ${family}`;
      width = Math.ceil(ruler.measureText(text).width) + 2;
      if (measured.size > 400) measured.clear();
      measured.set(key, width);
    }
    return width;
  }
  const buttonWidth = (name: ButtonName) => measure(el.buttons[name].textContent?.trim() ?? '', 600) + 18;
  const metrics = { text: (text: string) => measure(text), button: buttonWidth };

  /* ---------- colour ---------- */
  const tones = {} as Record<Tone, Rgb>;
  let body: Rgb = [255, 255, 255];
  let bodyFill = '#fff';
  let line: Rgb = [0, 0, 0];
  let shade = 0.05;

  function readTheme() {
    const color = (name: keyof PillElements['tones']) => parseColor(getComputedStyle(el.tones[name]).color);
    body = color('body');
    bodyFill = css(body);
    const edgeColor = color('line');
    const strength = edgeColor.alpha ?? 1;
    // The hairline is painted opaque so it reads the same over any window.
    line = body.map((c, i) => c + (edgeColor[i] - c) * strength) as Rgb;
    for (const tone of ['ink', 'voice', 'danger', 'warning'] as const) tones[tone] = color(tone);
    shade = body[0] + body[1] + body[2] > 382 ? 0.05 : 0.12;
    const font = getComputedStyle(el.inner);
    if (font.fontFamily !== family || parseFloat(font.fontSize) !== size) {
      family = font.fontFamily;
      size = parseFloat(font.fontSize) || 12;
      measured.clear();
    }
    for (const name of BUTTONS) {
      if (el.buttons[name].textContent?.trim()) el.buttons[name].style.width = `${buttonWidth(name)}px`;
    }
    if (state === 'idle') return draw();
    layout = null;
    update();
  }
  const css = (c: ArrayLike<number>) => `rgb(${Math.round(c[0])},${Math.round(c[1])},${Math.round(c[2])})`;

  /* ---------- pixel grid ---------- */
  let nudgeX = 0;
  let nudgeY = 0;
  let gap = EDGE_GAP;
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
    // Lands the first bar's left side on a device pixel; whole-pixel pitch does the rest.
    const lead = (STROKES - 1) / 2 * pitch + bar / 2;
    const nudge = (center: number) => grid(center - lead) - (center - lead);
    gap = grid(EDGE_GAP);
    nudgeX = nudge(CANVAS_W / 2);
    nudgeY = nudge(CANVAS_H / 2);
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
  let chasing = 0;
  /** A model is loading, for this many seconds, and how much of its finish is left to show. */
  let filling = false;
  let filled = 0;
  let bloom = 0;

  function aimInk(l: Layout, ox: number, oy: number, jump: boolean) {
    const g = glyphs[l.glyph];
    const bars = l.glyph === 'row' || l.glyph === 'column' || l.glyph === 'stack';
    voicing = isListening(state) && bars;
    chasing = l.glyph === 'spokes' ? 0.95 : l.glyph === 'ring' ? 0.8 : 0;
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
    const dx = row ? CANVAS_W / 2 + nudgeX : bars ? grid(ox + l.gx) : ox + l.gx;
    const dy = row ? grid(oy + l.gy) : bars ? CANVAS_H / 2 + nudgeY : oy + l.gy;
    aim(CX, dx, 'grow');
    aim(CY, dy, 'grow');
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
          node.classList.toggle('scroll', l.scroll);
          node.classList.toggle('more', l.scroll);
          node.scrollTop = 0;
          wordWaits = true;
          snap(WORD + word * 3, 0);
          snap(WORD + word * 3 + 1, x + (roll || edge === 'top' || edge === 'bottom' ? 0 : edge === 'right' ? 5 : -5));
          snap(WORD + word * 3 + 2, y + (roll ? 7 : 0));
        }
        el.words[word].classList.toggle('app', !!l.app);
        el.words[word].style.width = `${l.tw}px`;
        el.words[word].style.height = `${l.lines * LINE}px`;
        el.words[word].style.textAlign = isListening(state) && (edge === 'top' || edge === 'bottom') ? 'center' : 'left';
      }
      const o = WORD + word * 3;
      if (!wordWaits) aim(o, 1, 'fadeIn');
      aim(o + 1, x, 'move');
      aim(o + 2, y, 'move');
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
          aim(o + 1, x, 'move');
          aim(o + 2, y, 'move');
        }
        if (!buttonWaits[i]) aim(o, 1, 'fadeIn');
      } else {
        buttonWaits[i] = 0;
        aim(o, 0, 'fadeOut');
      }
      if (jump) snap(o, at ? 1 : 0);
      enable(i, at ? 1 : 0);
    });
  }

  /**
   * Lets new words and buttons in once there is room. These are conditions on
   * the springs, not timers, so an interruption can never strand one.
   */
  function openGates(): boolean {
    if (!layout) return false;
    let waiting = false;
    let leaving = false;
    for (let i = 0; i < WORDS; i++) if (i !== word && p[WORD + i * 3] > CLEAR) leaving = true;
    for (let i = 0; i < BUTTONS.length; i++) if (!buttonOn[i] && p[BUTTON + i * 3] > CLEAR) leaving = true;
    const left = originX(edge, p[W], gap);
    const top = originY(edge, p[H], gap);
    if (wordWaits) {
      const at = t[WORD + word * 3 + 1];
      const fits = at > left - 20 && at + layout.tw < left + p[W] + 20 && p[H] > layout.h - 14;
      const far = Math.abs(p[CX] - t[CX]) > 18 || Math.abs(p[CY] - t[CY]) > 18;
      if (leaving || far || !fits) waiting = true;
      else { wordWaits = false; aim(WORD + word * 3, 1, 'fadeIn'); }
    }
    for (let i = 0; i < BUTTONS.length; i++) {
      if (!buttonWaits[i]) continue;
      const o = BUTTON + i * 3;
      const width = el.buttons[BUTTONS[i]].textContent?.trim() ? buttonWidth(BUTTONS[i]) : 24;
      const fits = p[o + 1] > left - 1 && p[o + 1] + width < left + p[W] + 1 &&
        p[o + 2] > top - 1 && p[o + 2] + 24 < top + p[H] + 1;
      if (leaving || wordWaits || !fits) waiting = true;
      else { buttonWaits[i] = 0; aim(o, 1, 'fadeIn'); }
    }
    return waiting;
  }

  const TROUBLE = { muted: 'No mic input', unheard: 'Can’t hear you', weak: 'Too quiet' } as const;

  function note(): string {
    if (!isListening(state)) return '';
    if (view.demo) return '';
    const trouble = view.audio === 'muted' || (view.trouble && (view.audio === 'unheard' || view.audio === 'weak'))
      ? TROUBLE[view.audio] : '';
    if (namesApp()) return [view.context, trouble].filter(Boolean).join('\n');
    if (trouble) return trouble;
    if (details && state === 'handsfree') {
      const cleanup = cleanupLabel(view.cleanup);
      return [view.context, cleanup].filter(Boolean).join('\n');
    }
    return noteFor ?? '';
  }

  /** While another app records, the pill says so the whole time. */
  const namesApp = () => isListening(state) && view.app && !!view.context;

  function tone(): Tone {
    if (isListening(state)) {
      if (view.audio === 'muted') return 'danger';
      if (view.trouble && view.audio !== 'healthy') return 'warning';
      return view.audio === 'healthy' ? 'voice' : 'ink';
    }
    if (state === 'error') return 'danger';
    if ((state === 'paste_failed' && !view.copied) || state === 'clipboard_warning') return 'warning';
    return 'ink';
  }

  const LOADING = { speech: 'Loading speech model', cleanup: 'Loading cleanup model' } as const;
  const LABELS = { transcribing: 'Transcribing', cleaning: 'Cleaning up', pasting: 'Pasting' } as const;

  let wasWorking = false;
  let interactive = false;

  /** `swapped` means the old mark has just faded out inside a capsule that stays. */
  function update(swapped = false) {
    if (!view) return;
    if (state === 'idle') return leave();
    if (swapping) return wake();
    if (nextEdge !== edge) {
      if (p[SHOWN] > HIDDEN) {
        swapping = SHOWN;
        aim(SHOWN, 0, 'leave');
        return wake();
      }
      edge = nextEdge;
      layout = null;
    }

    const label = state === 'loading_model' ? (slow ? LOADING[view.loading] : '')
      : isWorking(state) && (slow || explain()) ? LABELS[state as keyof typeof LABELS] : '';
    const next = describe({
      edge, state, note: note(), app: namesApp(), label, message: view.message, muted: isListening(state) && view.audio === 'muted',
      copied: view.copied, tone: tone(),
    }, metrics);
    next.w = even(next.w);
    next.h = even(next.h);
    const entering = p[SHOWN] < HIDDEN;
    const live = Object.keys(next.buttons).length > 0;
    const same = layout && live === interactive && JSON.stringify(layout) === JSON.stringify(next);
    if (same && t[SHOWN] === 1) return wake();
    const moved = !layout || layout.w !== next.w || layout.h !== next.h || layout.glyph !== next.glyph || layout.text !== next.text;
    // The capsule stays if only the mark inside it changes.
    const markOnly = layout && layout.w === next.w && layout.h === next.h && !layout.text && !next.text;
    if (reduced && !entering && moved && !(swapped && markOnly)) {
      swapping = markOnly ? VEIL : SHOWN;
      aim(swapping, 0, 'fadeOut');
      return wake();
    }
    layout = next;
    const ox = originX(edge, next.w, gap);
    const oy = originY(edge, next.h, gap);
    const jump = entering || reduced;
    if (entering) snap(VEIL, 1);
    else aim(VEIL, 1, 'enter');
    const roll = !entering && !reduced && wasWorking && isWorking(state);
    wasWorking = isWorking(state);
    aimInk(next, ox, oy, jump);
    aimWords(next, ox, oy, jump, roll);
    aimButtons(next, ox, oy, jump);
    for (let i = 0; i < 3; i++) {
      aim(INK + i, tones[next.tone][i], 'tint');
      aim(RIM + i, next.rim === 'ink' ? line[i] : body[i] + (tones[next.rim][i] - body[i]) * 0.55, 'tint');
      if (jump) { snap(INK + i, t[INK + i]); snap(RIM + i, t[RIM + i]); }
    }
    if (reduced) {
      snap(W, next.w);
      snap(H, next.h);
      snap(SHIFT, 0);
    } else {
      if (entering) seed(next);
      const dw = next.w - p[W];
      const dh = next.h - p[H];
      // When one side opens while the other closes, the closing one goes first.
      const turn = dw * dh < 0;
      aim(W, next.w, dw < 0 ? (turn ? 'fold' : 'shrink') : turn ? 'open' : 'grow');
      aim(H, next.h, dh < 0 ? (turn ? 'fold' : 'shrink') : turn ? 'open' : 'grow');
      aim(SHIFT, 0, 'grow');
    }
    aim(SHOWN, 1, 'enter');
    interactive = live;
    el.pill.classList.toggle('live', interactive);
    el.stage.dataset.state = state;
    onRest({ rect: { x: ox, y: oy, width: next.w, height: next.h }, interactive, text: next.text.replace(/\n/g, ' ') });
    wake();
  }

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
      const rect = { x: originX(edge, 0, gap), y: originY(edge, 0, gap), width: 0, height: 0 };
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
      el.pill.classList.remove('live');
      el.stage.dataset.state = 'idle';
      wasWorking = false;
      onRest({ rect, interactive: false, text: '' });
    }
    wake();
  }

  /* ---------- signals that move the strokes ---------- */
  let turn = 0;
  let spoken = 0;
  function sampleVoice(now: number, dt: number) {
    spoken += dt;
    const heights = view.demo ? null : visualizer.step(now);
    const dim = view.audio === 'starting' || (view.audio === 'unheard' && !view.trouble) ? 0.5 : 1;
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
  function capsule(x: number, y: number, w: number, h: number, r: number) {
    paint.beginPath();
    paint.roundRect(x, y, w, h, Math.max(0, r));
  }

  function draw() {
    const shown = p[SHOWN];
    paint.setTransform(ratio, 0, 0, ratio, 0, 0);
    paint.clearRect(0, 0, CANVAS_W, CANVAS_H);
    if (shown <= 0) return;
    const w = Math.max(4, p[W]);
    const h = Math.max(4, p[H]);
    const [sx, sy] = shift();
    const x = originX(edge, w, gap) + sx;
    const y = originY(edge, h, gap) + sy;
    const r = Math.min(RADIUS, w / 2, h / 2);
    paint.lineWidth = 1.5;
    paint.strokeStyle = '#000';
    for (let i = 0; i < 3; i++) {
      const o = 0.5 + i;
      paint.globalAlpha = shade * (1 - i * 0.3);
      capsule(x - o, y - o + 1, w + o * 2, h + o * 2, r + o);
      paint.stroke();
    }
    paint.globalAlpha = 1;
    paint.fillStyle = bodyFill;
    capsule(x, y, w, h, r);
    paint.fill();
    paint.save();
    paint.clip();
    paint.lineCap = 'round';
    const cx = within(p[CX], x - sx, w) + sx;
    const cy = within(p[CY], y - sy, h) + sy;
    for (let i = 0; i < STROKES; i++) {
      const glow = Math.max(0, Math.min(1, p[GLOW + i])) * p[VEIL];
      if (glow < 0.02) continue;
      const half = Math.max(0.02, p[HALF + i]);
      const dx = Math.cos(p[ANGLE + i]) * half;
      const dy = Math.sin(p[ANGLE + i]) * half;
      // Mixed with the body instead of see-through, so touching ends never show.
      paint.strokeStyle = `rgb(${mixed(0, glow)},${mixed(1, glow)},${mixed(2, glow)})`;
      paint.lineWidth = Math.max(0.5, p[THICK + i]);
      paint.beginPath();
      paint.moveTo(cx + p[X + i] - dx, cy + p[Y + i] - dy);
      paint.lineTo(cx + p[X + i] + dx, cy + p[Y + i] + dy);
      paint.stroke();
    }
    paint.restore();
    const hair = Math.max(1, Math.round(scale)) / scale;
    paint.strokeStyle = `rgb(${Math.round(p[RIM])},${Math.round(p[RIM + 1])},${Math.round(p[RIM + 2])})`;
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
    const s = p[SHIFT];
    shiftOut[0] = edge === 'left' ? -s : edge === 'right' ? s : 0;
    shiftOut[1] = edge === 'top' ? -s : edge === 'bottom' ? s : 0;
    return shiftOut;
  }

  const last = new Float64Array(COUNT).fill(NaN);
  let lastBox = '';
  function place() {
    const w = Math.max(4, p[W]);
    const h = Math.max(4, p[H]);
    const [sx, sy] = shift();
    const x = originX(edge, w, gap) + sx;
    const y = originY(edge, h, gap) + sy;
    const box = `translate(${x.toFixed(2)}px,${y.toFixed(2)}px)`;
    if (box !== lastBox) {
      lastBox = box;
      el.pill.style.transform = box;
      el.inner.style.transform = `translate(${(sx - x).toFixed(2)}px,${(sy - y).toFixed(2)}px)`;
    }
    if (last[W] !== w) { last[W] = w; el.pill.style.width = `${w.toFixed(2)}px`; }
    if (last[H] !== h) { last[H] = h; el.pill.style.height = `${h.toFixed(2)}px`; }
    if (last[SHOWN] !== p[SHOWN]) { last[SHOWN] = p[SHOWN]; el.stage.style.opacity = p[SHOWN].toFixed(3); }
    for (let i = 0; i < WORDS; i++) placeLayer(WORD + i * 3, el.words[i], 0);
    for (let i = 0; i < BUTTONS.length; i++) placeLayer(BUTTON + i * 3, el.buttons[BUTTONS[i]], reduced ? 0 : 0.12);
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
  let frame = 0;
  let before = -1;
  const stats = { frames: 0, longest: 0, late: 0 };
  function wake() {
    if (frame) return;
    before = -1;
    frame = requestAnimationFrame(tick);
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
    else if (filling) sampleLoad(dt);
    else if (chasing) sampleWork(dt);
    const waiting = state !== 'idle' && !swapping && openGates();
    const still = springs.advance(dt);
    if (swapping && p[swapping] < HIDDEN) {
      const markFaded = swapping === VEIL;
      snap(swapping, 0);
      swapping = 0;
      if (!markFaded) layout = null;
      update(markFaded);
    }
    place();
    if (still && !waiting && state === 'idle' && !swapping) {
      frame = 0;
      voicing = false;
      filling = false;
      chasing = 0;
      onHidden?.();
      return;
    }
    const alive = !still || waiting || swapping || voicing || filling || chasing > 0;
    frame = alive ? requestAnimationFrame(tick) : 0;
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
  BUTTONS.forEach((_, i) => enable(i, 0));
  onMotion();

  return {
    stats,
    get resting() { return frame === 0; },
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
        if (!isListening(state)) noteFor = null;
        if (isListening(state) && !isListening(from)) {
          visualizer.reset();
          details = false;
        }
        if (isWorking(state) && !slow) {
          const wait = state !== 'loading_model' ? SLOW_MS : view.loadMs < QUICK_LOAD_MS ? QUICK_LOAD_MS : LOAD_WORDS_MS;
          slowTimer = setTimeout(() => { slow = true; update(); }, wait);
        }
      }
      // Only news gets words: a context that differs from the last dictation's.
      if (isListening(state) && !next.demo && !next.app && next.context && next.context !== knownContext) {
        knownContext = next.context;
        if (next.context !== 'Everywhere') {
          noteFor = next.context;
          clearTimeout(noteTimer);
          noteTimer = setTimeout(() => { noteFor = null; update(); }, NOTE_MS);
        }
      }
      update();
    },
    envelope: (samples: ArrayLike<number>) => visualizer.pushEnvelope(samples),
    point(on: boolean) {
      if (pointed === on) return;
      pointed = on;
      clearTimeout(detailsTimer);
      detailsTimer = setTimeout(() => {
        if (details === on) return;
        details = on;
        if (state === 'handsfree') update();
      }, on ? 350 : 250);
      if (!on) update();
    },
    readTheme,
    remeasure() { measured.clear(); family = ''; readTheme(); },
    destroy() {
      stopTimers();
      clearTimeout(detailsTimer);
      cancelAnimationFrame(frame);
      motion.removeEventListener('change', onMotion);
      dprQuery?.removeEventListener('change', watchRatio);
    },
  };
}
const SHORT_START = 16;

export function cleanupLabel(level: string | null) {
  switch (level) {
    case null: return '';
    case 'none': return 'No cleanup';
    case 'rules': return 'Basic cleanup';
    default: return `${level[0].toUpperCase()}${level.slice(1)} cleanup`;
  }
}
