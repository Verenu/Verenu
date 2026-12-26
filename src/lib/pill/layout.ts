/** Where everything in the pill rests, for each state on each screen edge. Pure. */
import type { GlyphName } from './glyphs';
import type { PillEdge } from './edge';
import type { PillState } from './controller';

/** The native window: `PILL_CANVAS_WIDTH` and `PILL_CANVAS_HEIGHT` in `pill_position.rs`. */
export const CANVAS_W = 400;
export const CANVAS_H = 200;
/** Space between the capsule and the screen edge. */
export const EDGE_GAP = 14;
export const SHORT = 32;
export const RADIUS = 16;
export const LINE = 16;
const VOICE = 86;
const HANDS = 126;
const MAX_LINES = 6;
/** An app's name is never cut, so it can take several lines of this width. */
const APP_W = 300;
const BUTTON = 24;

export const BUTTONS = ['dismiss', 'cancel', 'confirm', 'retry', 'resume', 'copy', 'unpaste'] as const;
export type ButtonName = (typeof BUTTONS)[number];
export type Tone = 'ink' | 'voice' | 'danger' | 'warning';

export type LayoutInput = {
  edge: PillEdge;
  state: PillState;
  /** Shown beside the voice, one part per line: the context, or what is wrong with the microphone. */
  note: string;
  /** The note names an app that is recording, so it is shown in full. */
  app?: boolean;
  /** Shown beside the working glyph. */
  label: string;
  message: string;
  muted: boolean;
  copied: boolean;
  /** Pointed at after a paste that can be taken back. */
  open: boolean;
  tone: Tone;
};

export type Metrics = {
  text: (text: string) => number;
  /** Width of a button with a word in it. */
  button: (name: ButtonName) => number;
};

export type Layout = {
  w: number;
  h: number;
  glyph: GlyphName;
  /** Glyph centre, and text and button corners, from the capsule's top left. */
  gx: number;
  gy: number;
  text: string;
  app?: boolean;
  lines: number;
  scroll: boolean;
  tx: number;
  ty: number;
  tw: number;
  tone: Tone;
  rim: Tone;
  buttons: Partial<Record<ButtonName, [x: number, y: number]>>;
};

/** Breaks text at spaces, and inside a word only when it cannot fit alone. */
export function wrap(text: string, max: number, width: Metrics['text']): string[] {
  const out: string[] = [];
  let line = '';
  for (const word of text.split(/\s+/)) {
    const joined = line ? `${line} ${word}` : word;
    if (width(joined) <= max) { line = joined; continue; }
    if (line) out.push(line);
    line = word;
    while (width(line) > max && line.length > 1) {
      let n = 1;
      while (n < line.length && width(line.slice(0, n + 1)) <= max) n++;
      out.push(line.slice(0, n));
      line = line.slice(n);
    }
  }
  out.push(line);
  return out;
}

/** One line if it is short, else the narrowest block with the same line count. */
function fit(text: string, width: Metrics['text']) {
  const one = width(text);
  if (one <= 220) return { text, tw: one, lines: 1 };
  let hi = 240;
  let lo = 120;
  const count = wrap(text, hi, width).length;
  while (hi - lo > 4) {
    const mid = (hi + lo) >> 1;
    if (wrap(text, mid, width).length > count) lo = mid;
    else hi = mid;
  }
  return { text: wrap(text, hi, width).join('\n'), tw: hi, lines: count };
}

function ellipsis(text: string, max: number, width: Metrics['text']) {
  if (width(text) <= max) return text;
  let n = text.length;
  while (n > 1 && width(`${text.slice(0, n).trimEnd()}…`) > max) n--;
  return `${text.slice(0, n).trimEnd()}…`;
}

const even = (n: number) => n + (n & 1);

export function describe(input: LayoutInput, metrics: Metrics): Layout {
  const { edge, state } = input;
  const side = edge === 'left' || edge === 'right';
  const mirror = edge === 'right';
  const out: Layout = {
    w: SHORT, h: SHORT, glyph: 'check', gx: 16, gy: 16, text: '', lines: 1, scroll: false,
    tx: 0, ty: 8, tw: 0, tone: input.tone, rim: 'ink', buttons: {},
  };

  if (state === 'recording' || state === 'handsfree') {
    const hands = state === 'handsfree';
    const long = hands ? HANDS : VOICE;
    if (input.muted) out.rim = 'danger';
    if (input.note) {
      const parts = input.note.split('\n');
      const cut = () => parts.map((part) => ellipsis(part, 150, metrics.text));
      const rows = input.app ? parts.flatMap((part) => wrap(part, APP_W, metrics.text)).slice(0, MAX_LINES)
        : side ? cut() : [cut().join(' · ')];
      out.app = input.app;
      out.text = rows.join('\n');
      out.lines = rows.length;
      out.tw = Math.max(...rows.map(metrics.text));
    }
    if (side) {
      // The voice stays against the edge and words open beside it. Hands-free
      // keeps its full column, so its buttons never move.
      out.w = SHORT + (out.text ? even(out.tw + 14) : 0);
      out.h = hands ? long : out.text ? (input.muted ? SHORT : 40) : long;
      out.glyph = input.muted ? 'micoff' : out.text && !hands ? 'stack' : 'column';
      out.gx = mirror ? out.w - 16 : 16;
      out.gy = out.h / 2;
      out.tx = mirror ? 14 : SHORT;
      out.ty = (out.h - out.lines * LINE) / 2;
      if (hands) {
        const x = mirror ? out.w - 28 : 4;
        out.buttons = { cancel: [x, 4], confirm: [x, out.h - 28] };
      }
    } else {
      // Words get their own row on the inner side; the voice row stays put.
      const row = out.text ? out.lines * LINE + (out.app ? 12 : 2) : 0;
      out.w = Math.max(long, even(out.tw + 32));
      out.h = SHORT + row;
      out.glyph = input.muted ? 'micoff' : 'row';
      out.gx = out.w / 2;
      out.gy = edge === 'top' ? 16 : out.h - 16;
      out.tx = (out.w - out.tw) / 2;
      out.ty = edge === 'top' ? SHORT + (out.app ? 3 : -5) : out.app ? 9 : 7;
      if (hands) {
        const y = out.gy - 12;
        out.buttons = { cancel: [out.w / 2 - HANDS / 2 + 4, y], confirm: [out.w / 2 + HANDS / 2 - 28, y] };
      }
    }
    return out;
  }

  let action: ButtonName | null = null;
  let dismiss = false;
  let words = input.message;
  switch (state) {
    case 'loading_model': case 'transcribing': out.glyph = 'spokes'; words = input.label; break;
    case 'cleaning': case 'pasting': out.glyph = 'ring'; words = input.label; break;
    case 'done': words = input.open ? 'Pasted' : ''; if (input.open) action = 'unpaste'; break;
    case 'undone': words = 'Paste undone'; break;
    case 'error': out.glyph = 'bang'; action = 'retry'; dismiss = true; out.rim = 'danger'; break;
    case 'cancelled': out.glyph = 'flat'; words = 'Cancelled'; action = 'resume'; dismiss = true; break;
    case 'interrupted': out.glyph = 'broken'; words = 'Interrupted'; action = 'resume'; dismiss = true; break;
    case 'paste_failed':
      dismiss = true;
      if (input.copied) words = 'Copied';
      else { out.glyph = 'bang'; action = 'copy'; out.rim = 'warning'; }
      break;
    case 'clipboard_warning': out.glyph = 'bang'; dismiss = true; out.rim = 'warning'; break;
    case 'copied': dismiss = true; break;
  }
  if (!words) return out;

  const fitted = fit(words, metrics.text);
  const actionW = action ? metrics.button(action) : 0;
  out.text = fitted.text;
  out.lines = Math.min(fitted.lines, MAX_LINES);
  out.scroll = fitted.lines > MAX_LINES;
  out.tw = fitted.tw + (out.scroll ? 6 : 0);
  const one = out.lines === 1;
  out.h = one ? SHORT : out.lines * LINE + 22;
  out.ty = one ? 8 : 11;
  // Past two lines the sign sits with the first line and the buttons stack.
  const tall = out.lines > 2;
  out.gy = tall ? out.ty + LINE / 2 : out.h / 2;
  const mid = out.h / 2 - BUTTON / 2;

  if (mirror) {
    // Read left to right, with the sign against the edge.
    const left = dismiss ? (tall ? 14 : 30) : 14;
    out.tx = left;
    const column = tall ? Math.max(actionW, dismiss ? BUTTON : 0) : actionW;
    out.w = even(Math.ceil(left + out.tw + (column ? 10 + column : 0) + (column && !tall ? 28 : 32)));
    if (tall) {
      const right = out.w - 34;
      if (dismiss) out.buttons.dismiss = [right - BUTTON, 7];
      if (action) out.buttons[action] = [right - actionW, out.h - BUTTON - 7];
    } else {
      if (dismiss) out.buttons.dismiss = [4, mid];
      if (action) out.buttons[action] = [out.tx + out.tw + 10, mid];
    }
    out.gx = out.w - 16;
  } else {
    out.tx = SHORT;
    let x = SHORT + out.tw;
    if (tall) {
      const column = Math.max(actionW, dismiss ? BUTTON : 0);
      out.w = even(Math.ceil(x + 10 + column + 7));
      if (dismiss) out.buttons.dismiss = [out.w - 7 - BUTTON, 7];
      if (action) out.buttons[action] = [out.w - 7 - actionW, out.h - BUTTON - 7];
    } else {
      if (action) { out.buttons[action] = [x + 10, mid]; x += 10 + actionW; }
      if (dismiss) { out.buttons.dismiss = [x + (action ? 2 : 4), mid]; x += (action ? 2 : 4) + BUTTON; }
      out.w = even(Math.ceil(x + (action || dismiss ? 4 : 14)));
    }
  }
  return out;
}

/** The capsule's top left corner in the window, held to its screen edge. */
export function originX(edge: PillEdge, w: number, gap = EDGE_GAP) {
  return edge === 'left' ? gap : edge === 'right' ? CANVAS_W - gap - w : (CANVAS_W - w) / 2;
}
export function originY(edge: PillEdge, h: number, gap = EDGE_GAP) {
  return edge === 'top' ? gap : edge === 'bottom' ? CANVAS_H - gap - h : (CANVAS_H - h) / 2;
}
