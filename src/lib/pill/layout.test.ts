import { describe as group, expect, test } from 'vitest';
import { PILL_EDGES } from './edge';
import type { PillState } from './controller';
import {
  BUTTONS, CANVAS_H, CANVAS_W, EDGE_GAP, LINE, MAX_DETAIL, ROW, describe, originX, originY, resized, wrap,
  type LayoutInput,
} from './layout';
import { MAX_ROWS } from './card';

const metrics = { text: (text: string) => text.length * 7 };
const STATES: PillState[] = [
  'recording', 'handsfree', 'loading_model', 'transcribing', 'cleaning', 'pasting', 'done', 'muted', 'unmuted',
];
const TEXTS = ['', 'Short', 'A sentence that runs on for long enough to need a second line', 'word '.repeat(120).trim(), 'x'.repeat(400)];

const input = (over: Partial<LayoutInput>): LayoutInput => ({
  edge: 'bottom', state: 'recording', note: '', label: '', trouble: null, tone: 'ink', ...over,
});

group.each(PILL_EDGES.map(({ id }) => id))('on the %s edge', (edge) => {
  for (const state of STATES) {
    test(`${state} keeps everything inside the capsule and the window`, () => {
      for (const text of TEXTS) for (const trouble of [null, 'muted', 'weak'] as const) {
        const l = describe(input({ edge, state, note: text, label: state === 'loading_model' ? 'Loading cleanup model' : 'Transcribing', trouble }), metrics);
        const x = originX(edge, l.w);
        const y = originY(edge, l.h);
        expect(x).toBeGreaterThanOrEqual(EDGE_GAP);
        expect(y).toBeGreaterThanOrEqual(EDGE_GAP);
        expect(x + l.w).toBeLessThanOrEqual(CANVAS_W - EDGE_GAP);
        expect(y + l.h).toBeLessThanOrEqual(CANVAS_H - EDGE_GAP);
        const words = l.text ? { x: l.tx, y: l.ty, w: l.tw, h: l.lines * LINE } : null;
        if (words) {
          expect(words.x).toBeGreaterThanOrEqual(0);
          expect(words.x + words.w).toBeLessThanOrEqual(l.w);
          expect(words.y).toBeGreaterThanOrEqual(0);
          expect(words.y + words.h).toBeLessThanOrEqual(l.h);
        }
        const boxes = BUTTONS.flatMap((name) => {
          const at = l.buttons[name];
          return at ? [{ x: at[0], y: at[1], w: 24, h: 24 }] : [];
        });
        for (const box of boxes) {
          expect(box.x).toBeGreaterThanOrEqual(3);
          expect(box.x + box.w).toBeLessThanOrEqual(l.w - 3);
          expect(box.y).toBeGreaterThanOrEqual(3);
          expect(box.y + box.h).toBeLessThanOrEqual(l.h - 3);
        }
        // The button that ends a mute is the speaker itself.
        const rest = [...boxes.filter(() => state !== 'muted'), { x: l.gx - 7, y: l.gy - 7, w: 14, h: 14 }];
        const listening = state === 'recording' || state === 'handsfree';
        const all = words && !listening ? [...rest, words] : rest;
        all.forEach((a, i) => all.slice(i + 1).forEach((b) => {
          const apart = a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
          expect(apart, `${state} "${text.slice(0, 12)}" ${JSON.stringify([a, b])}`).toBe(true);
        }));
      }
    });
  }

  test('the speaker holds still while the name of the device opens', () => {
    const at = (label: string) => {
      const l = describe(input({ edge, state: 'muted', label }), metrics);
      return { l, mark: [originX(edge, l.w) + l.gx, originY(edge, l.h) + l.gy] };
    };
    const [closed, open] = [at(''), at('Fold requested mute')];
    expect([closed.l.w, closed.l.h]).toEqual([32, 32]);
    expect(open.mark).toEqual(closed.mark);
    expect(open.l.text).toBe('Fold requested mute');
    expect(open.l.buttons.unmute).toEqual([open.l.gx - 12, open.l.gy - 12]);
    expect(describe(input({ edge, state: 'unmuted' }), metrics).buttons).toEqual({});
  });

  test('an app that is recording is named in full', () => {
    for (const note of ['App: Notes', `App: ${'W'.repeat(40)}`, `Browser: …${'x'.repeat(34)}\nCan’t hear you`]) {
      const l = describe(input({ edge, state: 'handsfree', note, app: true }), metrics);
      expect(l.text.replace(/\s/g, '')).toBe(note.replace(/\s/g, ''));
      expect(originX(edge, l.w)).toBeGreaterThanOrEqual(EDGE_GAP);
      expect(originX(edge, l.w) + l.w).toBeLessThanOrEqual(CANVAS_W - EDGE_GAP);
      if (edge === 'top' || edge === 'bottom') expect(l.h).toBe(32 + l.lines * LINE + 2);
    }
  });

  test('hands-free buttons stay put when words open', () => {
    const plain = describe(input({ edge, state: 'handsfree' }), metrics);
    const worded = describe(input({ edge, state: 'handsfree', note: 'Customer support\nLight cleanup' }), metrics);
    for (const name of ['cancel', 'confirm'] as const) {
      expect(originX(edge, worded.w) + worded.buttons[name]![0]).toBeCloseTo(originX(edge, plain.w) + plain.buttons[name]![0]);
      expect(originY(edge, worded.h) + worded.buttons[name]![1]).toBeCloseTo(originY(edge, plain.h) + plain.buttons[name]![1]);
    }
  });
});

group.each(PILL_EDGES.map(({ id }) => id))('the open card on the %s edge', (edge) => {
  const place = (over: Partial<LayoutInput>) => {
    const l = describe(input({ edge, ...over }), metrics);
    return { l, x: originX(edge, l.w), y: originY(edge, l.h) };
  };
  const OPEN = ['recording', 'handsfree', 'loading_model', 'transcribing', 'cleaning', 'pasting', 'done'] as const;

  test('keeps rows, buttons and glyph inside and apart', () => {
    for (const state of OPEN) for (let rows = 1; rows <= MAX_ROWS; rows++) {
      const { l, x, y } = place({ state, rows, more: true, label: 'Transcribing' });
      expect(x).toBeGreaterThanOrEqual(EDGE_GAP);
      expect(y).toBeGreaterThanOrEqual(EDGE_GAP);
      expect(x + l.w).toBeLessThanOrEqual(CANVAS_W - EDGE_GAP);
      expect(y + l.h).toBeLessThanOrEqual(CANVAS_H - EDGE_GAP);
      const boxes = [
        { x: l.rows!.x, y: l.rows!.y, w: l.rows!.w, h: rows * ROW },
        { x: l.gx - 7, y: l.gy - 7, w: 14, h: 14 },
        ...Object.values(l.buttons).map(([bx, by]) => ({ x: bx, y: by, w: 24, h: 24 })),
      ];
      boxes.forEach((a, i) => {
        expect(a.x).toBeGreaterThanOrEqual(3);
        expect(a.y).toBeGreaterThanOrEqual(3);
        expect(a.x + a.w).toBeLessThanOrEqual(l.w - 3);
        expect(a.y + a.h).toBeLessThanOrEqual(l.h - 3);
        boxes.slice(i + 1).forEach((b) => {
          const apart = a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
          expect(apart, `${state} ${rows} ${JSON.stringify([a, b])}`).toBe(true);
        });
      });
    }
  });

  test('covers the closed pill, so opening never leaves the pointer outside', () => {
    for (const state of OPEN) {
      const closed = place({ state, label: 'Transcribing' });
      const open = place({ state, rows: 2, more: true });
      expect(open.x).toBeLessThanOrEqual(closed.x);
      expect(open.y).toBeLessThanOrEqual(closed.y);
      expect(open.x + open.l.w).toBeGreaterThanOrEqual(closed.x + closed.l.w);
      expect(open.y + open.l.h).toBeGreaterThanOrEqual(closed.y + closed.l.h);
    }
  });

  test('leaves the finish and cancel buttons where they were', () => {
    for (const trouble of [null, 'muted', 'unheard', 'weak'] as const) {
      const closed = place({ state: 'handsfree', trouble });
      const open = place({ state: 'handsfree', trouble, rows: 2 });
      for (const name of ['cancel', 'confirm'] as const) {
        expect(open.x + open.l.buttons[name]![0]).toBeCloseTo(closed.x + closed.l.buttons[name]![0]);
        expect(open.y + open.l.buttons[name]![1]).toBeCloseTo(closed.y + closed.l.buttons[name]![1]);
      }
    }
  });

  test('shows a microphone problem as a sign, and only while closed', () => {
    expect(place({ state: 'handsfree', trouble: 'muted' }).l.face).toBe('micoff');
    expect(place({ state: 'handsfree', trouble: 'weak' }).l.face).toBe('warning');
    expect(place({ state: 'handsfree', trouble: 'muted', rows: 2 }).l.face).toBe('check');
    expect(place({ state: 'recording', trouble: 'muted' }).l.glyph).toBe('micoff');
    expect(place({ state: 'recording', trouble: 'unheard' }).l.buttons.sign).toBeDefined();
  });
});

group.each(PILL_EDGES.map(({ id }) => id))('a notice on the %s edge', (edge) => {
  const DETAILS = ['Undo to keep going.', 'Check that your microphone is unmuted, move closer, then try again. '.repeat(2), 'word '.repeat(300), 'x'.repeat(500)];
  const place = (text: string, action: 'retry' | null, detail: string) => {
    const l = describe(input({ edge, state: 'error', notice: { text, action, detail, sign: 'bang' } }), metrics);
    return { l, x: originX(edge, l.w), y: originY(edge, l.h) };
  };

  test('stays one line while closed', () => {
    for (const action of ['retry', null] as const) {
      const { l } = place('Couldn’t read the recording', action, '');
      expect(l.h).toBe(32);
      expect(l.lines).toBe(1);
      expect(l.rows).toBeNull();
    }
  });

  test('has dismiss first and the action last, like the normal buttons', () => {
    const { l } = place('Didn’t hear anything', 'retry', '');
    const [dismiss] = l.buttons.dismiss!;
    const [retry] = l.buttons.retry!;
    if (edge === 'left') expect([dismiss, retry]).toEqual([4, 30]);
    else {
      expect(retry).toBe(l.w - 28);
      expect(dismiss).toBe(edge === 'right' ? l.w - 54 : 4);
    }
  });

  test('keeps everything inside and apart, and the buttons still, when it opens', () => {
    for (const action of ['retry', null] as const) for (const text of ['Too short', 'Couldn’t read the recording']) for (const detail of DETAILS) {
      const closed = place(text, action, '');
      const open = place(text, action, detail);
      const { l, x, y } = open;
      expect(l.detail.length).toBeLessThanOrEqual(MAX_DETAIL);
      expect(x).toBeGreaterThanOrEqual(EDGE_GAP);
      expect(y).toBeGreaterThanOrEqual(EDGE_GAP);
      expect(x + l.w).toBeLessThanOrEqual(CANVAS_W - EDGE_GAP);
      expect(y + l.h).toBeLessThanOrEqual(CANVAS_H - EDGE_GAP);
      expect(x).toBeLessThanOrEqual(closed.x);
      expect(y).toBeLessThanOrEqual(closed.y);
      for (const name of ['dismiss', ...(action ? [action] : [])] as const) {
        expect(x + l.buttons[name]![0]).toBeCloseTo(closed.x + closed.l.buttons[name]![0]);
        expect(y + l.buttons[name]![1]).toBeCloseTo(closed.y + closed.l.buttons[name]![1]);
      }
      const boxes = [
        { x: l.rows!.x, y: l.rows!.y, w: l.rows!.w, h: l.rows!.n * ROW },
        { x: l.tx, y: l.ty, w: l.tw, h: LINE },
        { x: l.gx - 7, y: l.gy - 7, w: 14, h: 14 },
        ...Object.values(l.buttons).map(([bx, by]) => ({ x: bx, y: by, w: 24, h: 24 })),
      ];
      boxes.forEach((a, i) => {
        expect(a.x).toBeGreaterThanOrEqual(4);
        expect(a.y).toBeGreaterThanOrEqual(4);
        expect(a.x + a.w).toBeLessThanOrEqual(l.w - 4);
        expect(a.y + a.h).toBeLessThanOrEqual(l.h - 4);
        boxes.slice(i + 1).forEach((b) => {
          const apart = a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
          expect(apart, `"${text}" ${JSON.stringify([a, b])}`).toBe(true);
        });
      });
    }
  });
});

test('fitting a size to the pixels moves nothing on screen', () => {
  for (const { id: edge } of PILL_EDGES) {
    const l = describe(input({ edge, state: 'handsfree', rows: 2 }), metrics);
    const next = resized(l, edge, l.w + 1.6, l.h - 0.8);
    for (const name of ['cancel', 'confirm'] as const) {
      expect(originX(edge, next.w) + next.buttons[name]![0]).toBeCloseTo(originX(edge, l.w) + l.buttons[name]![0]);
      expect(originY(edge, next.h) + next.buttons[name]![1]).toBeCloseTo(originY(edge, l.h) + l.buttons[name]![1]);
    }
    expect(originY(edge, next.h) + next.gy).toBeCloseTo(originY(edge, l.h) + l.gy);
    expect(originX(edge, next.w) + next.rows!.x).toBeCloseTo(originX(edge, l.w) + l.rows!.x);
  }
});

test('wraps at spaces and breaks only words that cannot fit', () => {
  expect(wrap('one two three', 56, metrics.text)).toEqual(['one two', 'three']);
  expect(wrap('abcdefghij', 35, metrics.text)).toEqual(['abcde', 'fghij']);
});
