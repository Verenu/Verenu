import { customProvider } from '../../customProviders.svelte';
import { isAndroid } from '../../platform';
import type { ProviderId } from '../../settings';
import { providerDisplayLabel, splitModelId } from './models';
import { providerFacts } from './providerFacts';

export const THIS_DEVICE = isAndroid ? 'this phone' : 'this computer';

function isLoopback(url: string): boolean {
  try { return /^(localhost|127\.0\.0\.1|\[::1\])$/.test(new URL(url).hostname); } catch { return false; }
}

/** Whether a service keeps speech and text on this device, including an app such as Ollama that runs here. */
export function runsHere(provider: ProviderId): boolean {
  if (provider === 'local' || provider === 'apple-intelligence') return true;
  const custom = customProvider(provider);
  return !!custom && isLoopback(custom.base_url);
}

export type DictationRoute = { headline: string; detail: string };

/** The cloud services that do speech when it is more than one, by name. */
export type SharedSpeech = { names: string[]; how: 'fastest' | 'compared' };

/** Where a dictation goes and what that costs, worked out from both steps so it never promises more privacy than there is. */
export function dictationRoute(speechId: string, cleanupId: string | null, shared: SharedSpeech | null = null): DictationRoute {
  const speech = splitModelId(speechId)?.provider ?? null;
  const cleanup = cleanupId ? splitModelId(cleanupId)?.provider ?? null : null;
  if (!speech) return { headline: 'Nothing is chosen yet', detail: 'Pick what turns your speech into text below.' };

  if (shared && shared.names.length > 1) {
    const { names, how } = shared;
    const list = `${names.slice(0, -1).join(', ')} ${how === 'compared' ? 'and' : 'or'} ${names[names.length - 1]}`;
    return {
      headline: `Your voice goes to ${list}`,
      detail: how === 'compared'
        ? 'Both count toward your bill or plan.'
        : 'Starts with whichever has been fastest.',
    };
  }

  const speechHere = runsHere(speech);
  const cleanupHere = !cleanup || runsHere(cleanup);
  const speechName = providerDisplayLabel(speech);
  const cleanupName = cleanup ? providerDisplayLabel(cleanup) : '';
  const off = cleanup ? '' : ' Cleanup is off.';

  if (speechHere && cleanupHere) {
    return { headline: `Your voice stays on ${THIS_DEVICE}`, detail: `Free, private and works offline.${off}` };
  }
  if (speechHere) {
    return { headline: `Your voice stays on ${THIS_DEVICE}. The text goes to ${cleanupName}.`, detail: cost(cleanup!) };
  }
  if (cleanup === speech || !cleanup) {
    return { headline: `Your voice goes to ${speechName}`, detail: `${cost(speech)}${off}` };
  }
  return cleanupHere
    ? { headline: `Your voice goes to ${speechName}`, detail: cost(speech) }
    : { headline: `Your voice goes to ${speechName}. The text goes to ${cleanupName}.`, detail: `${speechName}: ${lowerCost(speech)}. ${cleanupName}: ${lowerCost(cleanup)}.` };
}

function lowerCost(provider: ProviderId): string {
  return (providerFacts(provider)?.cost ?? 'Billed by them').toLowerCase();
}

function cost(provider: ProviderId): string {
  const facts = providerFacts(provider);
  return facts ? `${facts.cost}.` : `${providerDisplayLabel(provider)} sets the price.`;
}
