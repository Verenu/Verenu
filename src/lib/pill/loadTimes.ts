export type ModelKind = 'speech' | 'cleanup';

const KEY = 'verenu:pill-load-ms';
const TYPICAL: Record<ModelKind, number> = { speech: 2500, cleanup: 5000 };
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
