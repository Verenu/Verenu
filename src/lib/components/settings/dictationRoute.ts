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

/** Every service that may hear a dictation, when speech is not left to the main model alone. */
export type SharedSpeech = { providers: ProviderId[]; how: 'fastest' | 'compared' };

/** The services outside this device that hear a dictation besides, or instead of, the main one. Empty when the main one says it all. */
export function alsoHeardBy(speech: ProviderId, shared: SharedSpeech | null): ProviderId[] {
  const away = shared?.providers.filter(provider => !runsHere(provider)) ?? [];
  return away.length > 1 || runsHere(speech) ? away : [];
}

/** The first service outside this device that takes over a step when what comes before it fails. */
export type AwayBackups = { speech: ProviderId | null; cleanup: ProviderId | null };

/** Where a dictation goes and what that costs, worked out from both steps so it never promises more privacy than there is. */
export function dictationRoute(speechId: string, cleanupId: string | null, shared: SharedSpeech | null = null, backups: AwayBackups | null = null): DictationRoute {
  const speech = splitModelId(speechId)?.provider ?? null;
  const cleanup = cleanupId ? splitModelId(cleanupId)?.provider ?? null : null;
  if (!speech) return { headline: 'Nothing is chosen yet', detail: 'Pick what turns your speech into text below.' };

  const away = alsoHeardBy(speech, shared);
  if (away.length) {
    const how = shared!.how;
    const names = away.map(providerDisplayLabel);
    const list = names.length > 1 ? `${names.slice(0, -1).join(', ')} ${how === 'compared' ? 'and' : 'or'} ${names[names.length - 1]}` : names[0];
    const text = cleanup && !runsHere(cleanup) && !away.includes(cleanup) ? `. The text goes to ${providerDisplayLabel(cleanup)}.` : '';
    return {
      headline: `Your voice goes to ${list}${text}`,
      detail: how === 'fastest' ? 'Starts with whichever has been fastest.'
        : names.length > 1 ? 'Both count toward your bill or plan.' : `Compared with the model on ${THIS_DEVICE}.`,
    };
  }

  const speechHere = runsHere(speech);
  const cleanupHere = !cleanup || runsHere(cleanup);
  const speechName = providerDisplayLabel(speech);
  const cleanupName = cleanup ? providerDisplayLabel(cleanup) : '';
  const off = cleanup ? '' : ' Cleanup is off.';

  if (speechHere) {
    const headline = `Your voice stays on ${THIS_DEVICE}${cleanupHere ? '' : `. The text goes to ${cleanupName}.`}`;
    if (backups?.speech) return { headline, detail: `If that fails, your voice goes to ${providerDisplayLabel(backups.speech)}.` };
    if (!cleanupHere) return { headline, detail: cost(cleanup!) };
    if (backups?.cleanup) return { headline, detail: `If cleanup fails, the text goes to ${providerDisplayLabel(backups.cleanup)}.` };
    return { headline, detail: `Free, private and works offline.${off}` };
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
