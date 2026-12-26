import { expect, it } from 'vitest';
import store from '../../../src-tauri/src/data/store/mod.rs?raw';
import { DEFAULT_PILL_EDGE, PILL_EDGES, normalizePillEdge } from './edge';

it('offers the screen edges the backend accepts, with the same default', () => {
  const declaration = store.match(/pub const PILL_EDGE_OPTIONS:\s*&\[&str\]\s*=\s*&\[([^\]]+)\];/);
  const rust = [...(declaration?.[1] ?? '').matchAll(/"([^"]+)"/g)].map((match) => match[1]);
  expect(PILL_EDGES.map((edge) => edge.id)).toEqual(rust);
  expect(DEFAULT_PILL_EDGE).toBe(rust[0]);
});

it('falls back to the default edge for anything else', () => {
  expect(normalizePillEdge('left')).toBe('left');
  expect(normalizePillEdge('middle')).toBe('bottom');
  expect(normalizePillEdge(null)).toBe('bottom');
});
