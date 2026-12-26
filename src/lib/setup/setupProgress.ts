import type { ProviderId } from '../settings';

/** The screens of setup in order. Their position is what `setup_progress.step` stores. */
export const SCENES = ['welcome', 'engine', 'key', 'microphone', 'try', 'choices', 'typing', 'done'] as const;
export type Scene = (typeof SCENES)[number];

export interface SetupProgress {
  step: number;
  provider?: ProviderId;
}

export function parseSetupProgress(raw: unknown, providers: readonly string[]): SetupProgress | null {
  if (!raw || typeof raw !== 'object') return null;
  const { step, provider } = raw as { step?: unknown; provider?: unknown };
  if (typeof step !== 'number' || !Number.isInteger(step) || step < 0) return null;
  const known = typeof provider === 'string' && providers.includes(provider);
  return known ? { step, provider: provider as ProviderId } : { step };
}

/**
 * Where to continue after a restart. Nobody lands on a screen that needs an engine
 * they do not have, including people whose progress was saved by the older, longer setup.
 */
export function resumeScene(
  savedStep: number,
  { asksPermission, engineReady, downloading }: { asksPermission: boolean; engineReady: boolean; downloading: boolean },
): Scene {
  const saved = SCENES[Math.min(Math.max(savedStep, 0), SCENES.length - 1)];
  if (saved === 'welcome' || saved === 'engine') return saved;
  if (!engineReady && !downloading) return saved === 'key' ? 'key' : 'engine';
  if (saved === 'microphone' || saved === 'key') return asksPermission ? 'microphone' : 'try';
  if (saved === 'try' || !engineReady) return 'try';
  return saved === 'typing' && !asksPermission ? 'done' : saved;
}
