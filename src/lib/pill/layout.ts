/** Where everything in the pill rests, for each state on each screen edge. Pure. */
import type { GlyphName } from './glyphs';
import type { PillEdge } from './edge';
import type { PillState } from './controller';
import type { Notice } from './notices';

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
/** Space at the capsule's end beside a button, and beside words. */
const END = 4;
/** The open card. One width for every state, so it holds still while its words change. */
export const CARD_W = 256;
export const ROW = 18;
/** The space kept for a row's time. */
export const TIME_W = 42;
const PAD = 14;
/** The explanation takes the first of these widths it fits in with `MAX_DETAIL` lines. */
const DETAIL_W = [256, 344];
const DETAIL_SIDE_W = [220, 272];
/** Who silenced this device. Names are short enough already, unless their letters are very wide. */
const MUTED_W = 320;
export const MAX_DETAIL = 7;

/**
 * `sign` only looks like a button: it shows what is wrong with the microphone. `unmute` lies
 * under the speaker and takes clicks on the whole capsule.
 */
export const BUTTONS = ['dismiss', 'cancel', 'confirm', 'retry', 'resume', 'copy', 'more', 'sign', 'unmute'] as const;
export type ButtonName = (typeof BUTTONS)[number];
export type Tone = 'ink' | 'voice' | 'danger' | 'warning';

export type Sign = 'micoff' | 'warning';

export type LayoutInput = {
  edge: PillEdge;
  state: PillState;
  /** Shown beside the voice, one part per line: the context, or what is wrong with the microphone. */
  note: string;
  /** The note names an app that is recording, so it is shown in full. */
  app?: boolean;
  /** Shown beside the working glyph, or above the speaker of a silenced device. */
  label: string;
  /** What went wrong, or what there is to choose. Its detail is only for an open pill. */
  notice?: Pick<Notice, 'text' | 'detail' | 'sign' | 'action'> | null;
  /** What is wrong with the microphone, shown as a sign. */
  trouble?: 'muted' | 'unheard' | 'weak' | null;
  /** How many rows the open card has. 0 keeps the pill closed. */
  rows?: number;
  /** Whether the card can show more, or less. */
  more?: boolean;
  tone: Tone;
};

export type Metrics = {
  text: (text: string) => number;
};

export type Layout = {
  w: number;
  h: number;
  glyph: GlyphName;
  /** Glyph centre, and text and button corners, from the capsule's top left. */
  gx: number;
  gy: number;
  text: string;
  lines: number;
  tx: number;
  ty: number;
  tw: number;
  tone: Tone;
  /** What the finish button shows while the pill is closed. */
  face: 'check' | Sign;
  /** The explanation, line by line. It fills the rows. */
  detail: string[];
  /** The card's rows: the left end of the first line, and how wide they are. */
  rows: { x: number; y: number; w: number; n: number } | null;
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

/** Lines of about the same length, in the first width that takes `MAX_DETAIL` lines or fewer. */
function paragraph(text: string, widths: number[], width: Metrics['text']) {
  const max = widths.find((one) => wrap(text, one, width).length <= MAX_DETAIL);
  if (!max) {
    const last = widths[widths.length - 1];
    const lines = wrap(text, last, width);
    return [...lines.slice(0, MAX_DETAIL - 1), ellipsis(lines.slice(MAX_DETAIL - 1, MAX_DETAIL + 1).join(' '), last, width)];
  }
  const count = wrap(text, max, width).length;
  let lo = max / 2;
  let hi = max;
  while (hi - lo > 4) {
    const mid = (hi + lo) / 2;
    if (wrap(text, mid, width).length > count) lo = mid;
    else hi = mid;
  }
  return wrap(text, hi, width);
}

export function ellipsis(text: string, max: number, width: Metrics['text']) {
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
    w: SHORT, h: SHORT, glyph: 'check', gx: 16, gy: 16, text: '', lines: 1,
    tx: 0, ty: 8, tw: 0, tone: input.tone, face: 'check', detail: [], rows: null, buttons: {},
  };
  const open = input.rows ?? 0;

  if (state === 'recording' || state === 'handsfree') {
    const hands = state === 'handsfree';
    const { trouble } = input;
    const sign: Sign | null = trouble === 'muted' ? 'micoff' : trouble ? 'warning' : null;
    // Without a finish button there is no place to swap, so a silent microphone
    // takes the voice's place and other trouble gets a place beside the voice.
    const beside = !hands && !open && sign === 'warning';
    const long = hands ? HANDS : VOICE + (beside ? BUTTON : 0);
    if (sign && !open) out.face = sign;
    if (open) {
      out.glyph = trouble === 'muted' && !hands ? 'micoff' : side ? 'column' : 'row';
      return card(out, edge, open, side ? long : 0, (l) => {
        if (!hands) return;
        l.buttons = side
          ? { cancel: [l.gx - 12, l.gy - HANDS / 2 + 4], confirm: [l.gx - 12, l.gy + HANDS / 2 - 28] }
          : { cancel: [l.gx - HANDS / 2 + 4, l.gy - 12], confirm: [l.gx + HANDS / 2 - 28, l.gy - 12] };
      });
    }
    if (input.note) {
      const parts = input.note.split('\n');
      const cut = () => parts.map((part) => ellipsis(part, 150, metrics.text));
      const rows = input.app ? parts.flatMap((part) => wrap(part, APP_W, metrics.text)).slice(0, MAX_LINES)
        : side ? cut() : [cut().join(' · ')];
      out.text = rows.join('\n');
      out.lines = rows.length;
      out.tw = Math.max(...rows.map(metrics.text));
    }
    const muted = trouble === 'muted' && !hands;
    if (side) {
      // The voice stays against the edge and words open beside it. Hands-free
      // keeps its full column, so its buttons never move.
      out.w = SHORT + (out.text ? even(out.tw + 14) : 0);
      out.h = hands || beside ? long : out.text ? (muted ? SHORT : 40) : long;
      out.glyph = muted ? 'micoff' : out.text && !hands && !beside ? 'stack' : 'column';
      out.gx = mirror ? out.w - 16 : 16;
      out.gy = beside ? VOICE / 2 : out.h / 2;
      out.tx = mirror ? 14 : SHORT;
      out.ty = (out.h - out.lines * LINE) / 2;
      const x = out.gx - 12;
      if (hands) out.buttons = { cancel: [x, 4], confirm: [x, out.h - 28] };
      if (beside) out.buttons = { sign: [x, out.h - 32] };
    } else {
      // Words get their own row on the inner side; the voice row stays put.
      const row = out.text ? out.lines * LINE + 2 : 0;
      out.w = Math.max(long, even(out.tw + 32));
      out.h = SHORT + row;
      out.glyph = muted ? 'micoff' : 'row';
      out.gx = out.w / 2 - (beside ? BUTTON / 2 : 0);
      out.gy = edge === 'top' ? 16 : out.h - 16;
      out.tx = (out.w - out.tw) / 2;
      out.ty = edge === 'top' ? SHORT - 5 : 7;
      const y = out.gy - 12;
      if (hands) out.buttons = { cancel: [out.w / 2 - HANDS / 2 + 4, y], confirm: [out.w / 2 + HANDS / 2 - 28, y] };
      if (beside) out.buttons = { sign: [out.w / 2 + long / 2 - 32, y] };
    }
    return out;
  }

  if (input.notice) return notice(out, edge, input.notice, metrics);

  if (state === 'muted' || state === 'unmuted') return speaker(out, edge, state === 'muted', input.label, metrics);

  switch (state) {
    case 'loading_model': out.glyph = 'dial'; break;
    case 'transcribing': out.glyph = 'spokes'; break;
    case 'cleaning': case 'pasting': out.glyph = 'ring'; break;
  }
  if (open) {
    return card(out, edge, open, side ? VOICE : 0, (l) => {
      if (!input.more) return;
      l.buttons = { more: side ? [l.gx - 12, l.gy + 15] : [l.w - 28, l.gy - 12] };
    });
  }
  if (!input.label || state === 'done') return out;
  // The mark stays against the edge and its name opens beside it.
  out.text = input.label;
  out.tw = metrics.text(out.text);
  out.w = even(SHORT + out.tw + PAD);
  out.gx = mirror ? out.w - 16 : 16;
  out.tx = mirror ? PAD : SHORT;
  return out;
}

/**
 * Another device keeps this one silent. The speaker holds still under the pointer, and who it
 * was opens on its inner side.
 */
function speaker(out: Layout, edge: PillEdge, silent: boolean, label: string, metrics: Metrics): Layout {
  out.glyph = silent ? 'silent' : 'sound';
  if (label) {
    out.text = ellipsis(label, MUTED_W, metrics.text);
    out.tw = metrics.text(out.text);
    if (edge === 'left' || edge === 'right') {
      out.w = even(Math.ceil(SHORT + out.tw + PAD));
      out.gx = edge === 'right' ? out.w - 16 : 16;
      out.tx = edge === 'right' ? PAD : SHORT;
    } else {
      out.w = even(Math.ceil(out.tw + 32));
      out.h = SHORT + LINE + 4;
      out.gx = out.w / 2;
      out.gy = edge === 'top' ? 16 : out.h - 16;
      out.tx = (out.w - out.tw) / 2;
      out.ty = edge === 'top' ? SHORT - 3 : 7;
    }
  }
  if (silent) out.buttons = { unmute: [out.gx - BUTTON / 2, out.gy - BUTTON / 2] };
  return out;
}

/**
 * A sign, a few words, and buttons where the normal ones are: dismiss first and
 * the action last, or both against the edge when the pill hangs on a side.
 * Pointing at it adds the explanation and leaves this line, and so the buttons,
 * where they were.
 */
function notice(out: Layout, edge: PillEdge, { text, detail, sign, action }: NonNullable<LayoutInput['notice']>, metrics: Metrics): Layout {
  const side = edge === 'left' || edge === 'right';
  const mid = (SHORT - BUTTON) / 2;
  const buttons: [ButtonName, number][] = [];
  let x = END;
  const button = (name: ButtonName | null, gap: number) => {
    if (!name) return;
    buttons.push([name, x]);
    x += BUTTON + gap;
  };
  const words = () => {
    out.gx = x + 9;
    out.tx = out.gx + 12;
    out.tw = metrics.text(text);
    x = out.tx + out.tw;
  };
  out.glyph = sign;
  out.text = text;
  if (edge === 'left') {
    button('dismiss', 2);
    button(action, 6);
    words();
    x += PAD;
  } else if (edge === 'right') {
    x = PAD - 2;
    words();
    x += 8;
    button('dismiss', action ? 2 : 0);
    button(action, 0);
    x += END;
  } else {
    button('dismiss', 2);
    words();
    x += action ? 8 : PAD;
    button(action, END);
  }
  out.w = even(Math.ceil(x));
  const last = out.w - x;
  const wordsAt = out.tx;
  const place = (dx: number, dy: number) => {
    for (const [name, at] of buttons) {
      // Rounding goes between the words and the buttons after them.
      out.buttons[name] = [at + dx + (at > wordsAt ? last : 0), mid + dy];
    }
  };
  if (!detail) {
    place(0, 0);
    return out;
  }

  const kept = paragraph(detail, side ? DETAIL_SIDE_W : DETAIL_W, metrics.text);
  out.detail = kept;
  const n = kept.length;
  const block = Math.max(...kept.map(metrics.text));
  const closed = out.w;
  if (side) {
    // The first line moves up to make room. The buttons are level with the middle.
    out.w = even(closed + Math.max(0, block - out.tw));
    out.h = even((n + 1) * ROW + 20);
    const top = (out.h - (n + 1) * ROW) / 2;
    out.gy = top + ROW / 2;
    out.ty = top + (ROW - LINE) / 2;
    out.rows = { x: out.tx, y: top + ROW, w: block, n };
    place(edge === 'left' ? 0 : out.w - closed, (out.h - SHORT) / 2);
  } else {
    out.w = even(Math.max(closed, block + PAD * 2));
    out.h = SHORT + n * ROW + 10;
    const dx = (out.w - closed) / 2;
    const dy = edge === 'top' ? 0 : out.h - SHORT;
    out.gx += dx;
    out.tx += dx;
    out.gy += dy;
    out.ty += dy;
    out.rows = { x: PAD, y: edge === 'top' ? SHORT - 1 : 10, w: out.w - PAD * 2, n };
    place(dx, dy);
  }
  return out;
}

/**
 * The open card. The glyph stays on its side of the pill, where the pointer
 * found it, and the rows open inward from there.
 */
function card(out: Layout, edge: PillEdge, n: number, least: number, controls: (out: Layout) => void): Layout {
  const side = edge === 'left' || edge === 'right';
  const rows = n * ROW;
  out.w = CARD_W + (side ? SHORT - PAD : 0);
  if (side) {
    out.h = even(Math.max(least, rows + 22));
    out.gx = edge === 'right' ? out.w - 16 : 16;
    out.gy = out.h / 2;
    out.rows = { x: edge === 'right' ? PAD : SHORT + 2, y: (out.h - rows) / 2, w: out.w - SHORT - PAD - 2, n };
  } else {
    out.h = rows + 12 + SHORT;
    out.gx = out.w / 2;
    out.gy = edge === 'top' ? 16 : out.h - 16;
    out.rows = { x: PAD, y: edge === 'top' ? SHORT : 11, w: out.w - PAD * 2, n };
  }
  controls(out);
  return out;
}

/**
 * Gives the capsule a size that fits the screen's pixels. What is in it keeps its
 * distance from the edge that holds the pill, so nothing on screen shifts.
 */
export function resized(l: Layout, edge: PillEdge, w: number, h: number): Layout {
  const dx = (w - l.w) * ANCHORS[edge][0];
  const dy = (h - l.h) * ANCHORS[edge][1];
  const out = { ...l, w, h, gx: l.gx + dx, gy: l.gy + dy, tx: l.tx + dx, ty: l.ty + dy, buttons: { ...l.buttons } };
  if (l.rows) out.rows = { ...l.rows, x: l.rows.x + dx, y: l.rows.y + dy };
  for (const [name, [x, y]] of Object.entries(l.buttons)) out.buttons[name as ButtonName] = [x + dx, y + dy];
  return out;
}

/** Where each edge holds the pill: 0 is the left or top of the window, 1 the right or bottom. */
export const ANCHORS: Record<PillEdge, readonly [x: number, y: number]> = {
  bottom: [0.5, 1], top: [0.5, 0], left: [0, 0.5], right: [1, 0.5],
};
/** The start of something `size` long in a window `room` long, held at `anchor`. */
export const held = (anchor: number, room: number, size: number, gap: number) => gap + anchor * (room - gap * 2 - size);

/** The capsule's top left corner in the window, held to its screen edge. */
export const originX = (edge: PillEdge, w: number, gap = EDGE_GAP) => held(ANCHORS[edge][0], CANVAS_W, w, gap);
export const originY = (edge: PillEdge, h: number, gap = EDGE_GAP) => held(ANCHORS[edge][1], CANVAS_H, h, gap);
