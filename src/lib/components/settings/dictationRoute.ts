import { isAndroid } from '../../platform';
import type { ProviderId } from '../../settings';

export const THIS_DEVICE = isAndroid ? 'this phone' : 'this computer';

export function isLoopback(url: string): boolean {
  try { return /^(localhost|127\.0\.0\.1|\[::1\])$/.test(new URL(url).hostname); } catch { return false; }
}

export function runsHere(provider: ProviderId): boolean {
  return provider === 'local' || provider === 'apple-intelligence';
}

export type SharedSpeech = { providers: ProviderId[]; how: 'fastest' | 'compared' };

export function alsoHeardBy(speech: ProviderId, shared: SharedSpeech | null): ProviderId[] {
  const away = shared?.providers.filter(provider => !runsHere(provider)) ?? [];
  return away.length > 1 || runsHere(speech) ? away : [];
}
