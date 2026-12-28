/** One entry of `pipeline/steps.rs`, on this page's clock. */
export type Step = {
  id: number;
  kind: 'record' | 'check' | 'load' | 'transcribe' | 'clean' | 'paste';
  /** The service, or the app that gets the text. */
  service: string | null;
  local: boolean;
  state: 'running' | 'done' | 'failed' | 'skipped' | 'dropped';
  reason: string | null;
  startedAt: number;
  took: number | null;
};

/** Accepts what the backend sent and moves its ages onto this page's clock. */
export function readSteps(value: unknown, now: number): Step[] {
  if (!Array.isArray(value)) return [];
  return value.flatMap((item): Step[] => {
    if (typeof item !== 'object' || item === null) return [];
    const { id, kind, service, local, state, reason, age, took } = item as Record<string, unknown>;
    if (typeof id !== 'number' || typeof kind !== 'string' || typeof state !== 'string' || typeof age !== 'number') return [];
    return [{
      id, kind: kind as Step['kind'], state: state as Step['state'], local: local === true,
      service: typeof service === 'string' && service.trim() ? service.trim() : null,
      reason: typeof reason === 'string' ? reason : null,
      startedAt: now - age, took: typeof took === 'number' ? took : null,
    }];
  });
}
