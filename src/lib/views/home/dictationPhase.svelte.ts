import { listen } from '../../tauri';

export type DictationPhase = 'ready' | 'listening' | 'writing';
const PHASES: Record<string, DictationPhase> = {
  recording: 'listening', handsfree: 'listening',
  processing: 'writing', transcribing: 'writing', loading_local_model: 'writing', loading_model: 'writing',
};

/** Followed from the first visit to Home on, so coming back in the middle of a dictation shows it. */
export const dictation = $state({ phase: 'ready' as DictationPhase });
let following = false;

export function followDictation(): void {
  if (following) return;
  following = true;
  const hear = ({ payload }: { payload: { state?: string } | null }) => { dictation.phase = PHASES[payload?.state ?? ''] ?? 'ready'; };
  // A dev session has no pill window, so it names the state in an event of its own.
  for (const event of ['pill-snapshot', 'verenu:pill-state']) listen<{ state?: string } | null>(event, hear).catch(() => { following = false; });
}
