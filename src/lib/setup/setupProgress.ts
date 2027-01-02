import type { ProviderId } from '../settings';

export const SCENES = ['welcome', 'engine', 'key', 'microphone', 'try', 'choices', 'typing', 'devices', 'done'] as const;
export type Scene = (typeof SCENES)[number];

export const SETUP_PROGRESS_VERSION = 3;

export interface SetupProgress {
  version?: number;
  step: number;
  provider?: ProviderId;
  downloading?: string[];
}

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
    ...(agreed.length ? { downloading: agreed } : {}),
  };
}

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
