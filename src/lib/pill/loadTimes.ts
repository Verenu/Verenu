/**
 * How long each kind of local model took to load last time. It paces the dial
 * while the next one loads; only the backend decides when loading is over.
 */
export type ModelKind = 'speech' | 'cleanup';

const KEY = 'verenu:pill-load-ms';
/** Before the first measurement. */
const TYPICAL: Record<ModelKind, number> = { speech: 2500, cleanup: 5000 };
/** Shorter waits are the end of a load that began while the user was speaking. */
const TOO_SHORT = 300;
const TOO_LONG = 60_000;

function read(): Partial<Record<ModelKind, number>> {
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? '{}');
    return typeof saved === 'object' && saved ? saved : {};
  } catch {
    return {};
  }
}

export const loadTimes = {
  expected(kind: ModelKind): number {
    const ms = Number(read()[kind]);
    return ms >= TOO_SHORT && ms <= TOO_LONG ? ms : TYPICAL[kind];
  },
  remember(kind: ModelKind, ms: number) {
    if (!(ms >= TOO_SHORT && ms <= TOO_LONG)) return;
    try { localStorage.setItem(KEY, JSON.stringify({ ...read(), [kind]: Math.round(ms) })); } catch {}
  },
};
