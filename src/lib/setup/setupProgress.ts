import type { ProviderId } from '../settings';

/** The screens of setup in order. Their position is what `setup_progress.step` stores. */
export const SCENES = ['welcome', 'engine', 'key', 'microphone', 'try', 'choices', 'typing', 'devices', 'done'] as const;
export type Scene = (typeof SCENES)[number];

/** Marks steps that count `SCENES`. Version 2 had no `devices`. The longer setup before it saved steps without a version. */
export const SETUP_PROGRESS_VERSION = 3;

export interface SetupProgress {
  version?: number;
  step: number;
  provider?: ProviderId;
  /** The speech models the person agreed to download. */
  downloading?: string[];
}

/** The longer setup: 0 intro, 1 analytics, 2 provider, 3 key or model, then permissions and the rest. */
function sceneOfOlderStep(step: number, provider: string | null): Scene {
  if (step === 0) return 'welcome';
  if (step < 3) return 'engine';
  if (step === 3) return provider && provider !== 'local' ? 'key' : 'engine';
  return 'microphone';
}

function sceneIndex(version: unknown, step: number, provider: string | null): number {
  if (version === SETUP_PROGRESS_VERSION) return step;
  if (version === 2) return step >= SCENES.indexOf('devices') ? step + 1 : step;
  return SCENES.indexOf(sceneOfOlderStep(step, provider));
}

export function parseSetupProgress(raw: unknown, providers: readonly string[]): SetupProgress | null {
  if (!raw || typeof raw !== 'object') return null;
  const { version, step, provider, downloading } = raw as Partial<Record<keyof SetupProgress, unknown>>;
  if (typeof step !== 'number' || !Number.isInteger(step) || step < 0) return null;
  const known = typeof provider === 'string' && providers.includes(provider) ? provider as ProviderId : null;
  const agreed = (version === SETUP_PROGRESS_VERSION || version === 2) && Array.isArray(downloading)
    ? downloading.filter((id): id is string => typeof id === 'string') : [];
  return {
    step: sceneIndex(version, step, known),
    ...(known ? { provider: known } : {}),
    // The longer setup had other downloads, and only said that there was one. Those have to be agreed to again.
    ...(agreed.length ? { downloading: agreed } : {}),
  };
}

/**
 * Where to continue after a restart. Nobody lands on a screen that needs an engine
 * they do not have.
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
