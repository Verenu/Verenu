import { describe as group, expect, test } from 'vitest';
import { PILL_EDGES } from './edge';
import type { PillState } from './controller';
import {
  BUTTONS, CANVAS_H, CANVAS_W, EDGE_GAP, LINE, describe, originX, originY, wrap,
  type ButtonName, type LayoutInput,
} from './layout';

const WORDED = { retry: 50, resume: 48, copy: 50, unpaste: 48 } as Partial<Record<ButtonName, number>>;
const metrics = { text: (text: string) => text.length * 7, button: (name: ButtonName) => WORDED[name] ?? 24 };
const STATES: PillState[] = [
  'recording', 'handsfree', 'loading_model', 'transcribing', 'cleaning', 'pasting', 'done', 'undone',
  'error', 'cancelled', 'interrupted', 'paste_failed', 'copied', 'clipboard_warning',
];
const TEXTS = ['', 'Short', 'A sentence that runs on for long enough to need a second line', 'word '.repeat(120).trim(), 'x'.repeat(400)];

const input = (over: Partial<LayoutInput>): LayoutInput => ({
  edge: 'bottom', state: 'recording', note: '', label: '', message: '', muted: false, copied: false, open: false, tone: 'ink', ...over,
});

group.each(PILL_EDGES.map(({ id }) => id))('on the %s edge', (edge) => {
  for (const state of STATES) {
    test(`${state} keeps everything inside the capsule and the window`, () => {
      for (const text of TEXTS) for (const open of [false, true]) for (const muted of [false, true]) {
        const l = describe(input({ edge, state, note: text, label: text, message: text, open, muted }), metrics);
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
          return at ? [{ x: at[0], y: at[1], w: metrics.button(name), h: 24 }] : [];
        });
        for (const box of boxes) {
          expect(box.x).toBeGreaterThanOrEqual(3);
          expect(box.x + box.w).toBeLessThanOrEqual(l.w - 3);
          expect(box.y).toBeGreaterThanOrEqual(3);
          expect(box.y + box.h).toBeLessThanOrEqual(l.h - 3);
        }
        const rest = [...boxes, { x: l.gx - 7, y: l.gy - 7, w: 14, h: 14 }];
        const listening = state === 'recording' || state === 'handsfree';
        const all = words && !listening ? [...rest, words] : rest;
        all.forEach((a, i) => all.slice(i + 1).forEach((b) => {
          const apart = a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
          expect(apart, `${state} "${text.slice(0, 12)}" ${JSON.stringify([a, b])}`).toBe(true);
        }));
      }
    });
  }

  test('an app that is recording is named in full', () => {
    for (const note of ['App: Notes', `App: ${'W'.repeat(40)}`, `Browser: …${'x'.repeat(34)}\nCan’t hear you`]) {
      const l = describe(input({ edge, state: 'handsfree', note, app: true }), metrics);
      expect(l.text.replace(/\s/g, '')).toBe(note.replace(/\s/g, ''));
      expect(originX(edge, l.w)).toBeGreaterThanOrEqual(EDGE_GAP);
      expect(originX(edge, l.w) + l.w).toBeLessThanOrEqual(CANVAS_W - EDGE_GAP);
      if (edge === 'top' || edge === 'bottom') expect(l.h).toBeGreaterThanOrEqual(32 + l.lines * LINE + 6);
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

test('wraps at spaces and breaks only words that cannot fit', () => {
  expect(wrap('one two three', 56, metrics.text)).toEqual(['one two', 'three']);
  expect(wrap('abcdefghij', 35, metrics.text)).toEqual(['abcde', 'fghij']);
});
