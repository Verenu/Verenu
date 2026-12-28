import { isAndroid } from '../../platform';
import type { ProviderId } from '../../settings';

export const THIS_DEVICE = isAndroid ? 'this phone' : 'this computer';

export function isLoopback(url: string): boolean {
  try { return /^(localhost|127\.0\.0\.1|\[::1\])$/.test(new URL(url).hostname); } catch { return false; }
}

/** Whether Verenu itself runs a model here, so nothing leaves this device. */
export function runsHere(provider: ProviderId): boolean {
  return provider === 'local' || provider === 'apple-intelligence';
}

/** Every service that may hear a dictation, when speech is not left to the main model alone. */
export type SharedSpeech = { providers: ProviderId[]; how: 'fastest' | 'compared' };

/** The services outside this device that hear a dictation besides, or instead of, the main one. Empty when the main one says it all. */
export function alsoHeardBy(speech: ProviderId, shared: SharedSpeech | null): ProviderId[] {
  const away = shared?.providers.filter(provider => !runsHere(provider)) ?? [];
  return away.length > 1 || runsHere(speech) ? away : [];
}
