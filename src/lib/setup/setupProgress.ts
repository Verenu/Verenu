import type { ProviderId } from '../settings';

/** The screens of setup in order. Their position is what `setup_progress.step` stores. */
export const SCENES = ['welcome', 'engine', 'key', 'microphone', 'try', 'choices', 'typing', 'done'] as const;
export type Scene = (typeof SCENES)[number];

/** Marks steps that count `SCENES`. The longer setup before it saved steps without a version. */
export const SETUP_PROGRESS_VERSION = 2;

export interface SetupProgress {
  version?: number;
  step: number;
  provider?: ProviderId;
  /** The person agreed to download the speech model. */
  downloading?: boolean;
}

/** The longer setup: 0 intro, 1 analytics, 2 provider, 3 key or model, then permissions and the rest. */
function sceneOfOlderStep(step: number, provider: string | null): Scene {
  if (step === 0) return 'welcome';
  if (step < 3) return 'engine';
  if (step === 3) return provider && provider !== 'local' ? 'key' : 'engine';
  return 'microphone';
}

export function parseSetupProgress(raw: unknown, providers: readonly string[]): SetupProgress | null {
  if (!raw || typeof raw !== 'object') return null;
  const { version, step, provider, downloading } = raw as Partial<Record<keyof SetupProgress, unknown>>;
  if (typeof step !== 'number' || !Number.isInteger(step) || step < 0) return null;
  const known = typeof provider === 'string' && providers.includes(provider) ? provider as ProviderId : null;
  return {
    step: version === SETUP_PROGRESS_VERSION ? step : SCENES.indexOf(sceneOfOlderStep(step, known)),
    ...(known ? { provider: known } : {}),
    // The longer setup had other downloads, so the ones here still have to be agreed to.
    ...(version === SETUP_PROGRESS_VERSION && downloading === true ? { downloading } : {}),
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
