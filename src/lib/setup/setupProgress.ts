import type { ProviderId } from '../settings';

/** The screens of setup in order. Their position is what `setup_progress.step` stores. */
export const SCENES = ['welcome', 'engine', 'key', 'permissions', 'try', 'done'] as const;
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
  { hasPermissionScene, engineReady, downloading }: { hasPermissionScene: boolean; engineReady: boolean; downloading: boolean },
): Scene {
  const saved = SCENES[Math.min(Math.max(savedStep, 0), SCENES.length - 1)];
  if (saved === 'welcome' || saved === 'engine') return saved;
  if (!engineReady && !downloading) return saved === 'key' ? 'key' : 'engine';
  if (saved === 'permissions' || saved === 'key') return hasPermissionScene ? 'permissions' : 'try';
  return saved === 'done' && !engineReady ? 'try' : saved;
}

export function resumeStep(
  saved: number,
  { apiKeyStep, doneStep, keyReady }: { apiKeyStep: number; doneStep: number; keyReady: boolean },
): number {
  const bounded = Math.min(Math.max(saved, 0), doneStep);
  return !keyReady && bounded > apiKeyStep ? apiKeyStep : bounded;
}
