export type PillEdge = 'bottom' | 'top' | 'left' | 'right';

/** Mirrors `PILL_EDGE_OPTIONS` in `src-tauri/src/data/store/mod.rs`. */
export const PILL_EDGES: { id: PillEdge; label: string }[] = [
  { id: 'bottom', label: 'Bottom' },
  { id: 'top', label: 'Top' },
  { id: 'left', label: 'Left' },
  { id: 'right', label: 'Right' },
];

export const DEFAULT_PILL_EDGE: PillEdge = 'bottom';

export function normalizePillEdge(value: unknown): PillEdge {
  return PILL_EDGES.some((edge) => edge.id === value) ? (value as PillEdge) : DEFAULT_PILL_EDGE;
}
