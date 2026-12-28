import { customProvider } from '../../customProviders.svelte';
import { isAndroid } from '../../platform';
import type { ProviderId } from '../../settings';
import { providerDisplayLabel, splitModelId } from './models';
import { providerFacts } from './providerFacts';

export const THIS_DEVICE = isAndroid ? 'this phone' : 'this computer';

export function isLoopback(url: string): boolean {
  try { return /^(localhost|127\.0\.0\.1|\[::1\])$/.test(new URL(url).hostname); } catch { return false; }
}

/** An app at an address on this device, such as Ollama. It may still pass what it gets on, so it never counts as private. */
function isLocalApp(provider: ProviderId): boolean {
  const custom = customProvider(provider);
  return !!custom && isLoopback(custom.base_url);
}

/** Whether Verenu itself runs a model here, so nothing leaves this device. */
export function runsHere(provider: ProviderId): boolean {
  return provider === 'local' || provider === 'apple-intelligence';
}

export type DictationRoute = { headline: string; detail: string };

/** Every service that may hear a dictation, when speech is not left to the main model alone. */
export type SharedSpeech = { providers: ProviderId[]; how: 'fastest' | 'compared' };

/** The services outside this device that hear a dictation besides, or instead of, the main one. Empty when the main one says it all. */
export function alsoHeardBy(speech: ProviderId, shared: SharedSpeech | null): ProviderId[] {
  const away = shared?.providers.filter(provider => !runsHere(provider)) ?? [];
  return away.length > 1 || runsHere(speech) ? away : [];
}

/** The services outside this device that may take over a step when what comes before them fails. */
export type AwayBackups = { speech: ProviderId[]; cleanup: ProviderId[] };

function join(providers: ProviderId[], word: 'and' | 'or'): string {
  const names = providers.map(providerDisplayLabel);
  return names.length > 1 ? `${names.slice(0, -1).join(', ')} ${word} ${names[names.length - 1]}` : names[0];
}

const FASTEST_FIRST = 'Starts with whichever has been fastest.';

/**
 * Where a dictation goes and what that costs, worked out from both steps so it never promises more privacy than there is.
 * `cleaners` lists every service that may clean up the text first, and is empty when cleanup is off.
 */
export function dictationRoute(speechId: string, cleaners: ProviderId[], shared: SharedSpeech | null = null, backups: AwayBackups | null = null, cleanupDown = false): DictationRoute {
  const speech = splitModelId(speechId)?.provider ?? null;
  if (!speech) return { headline: 'Nothing is chosen yet', detail: 'Pick what turns your speech into text below.' };

  const also = alsoHeardBy(speech, shared);
  const listeners = also.length ? also : runsHere(speech) ? [] : [speech];
  const compared = also.length > 0 && shared!.how === 'compared';
  const readers = cleaners.filter(provider => !runsHere(provider));
  // A service that already hears the voice needs no second mention.
  const text = readers.every(provider => listeners.includes(provider)) ? '' : `. The text goes to ${join(readers, 'or')}.`;
  // Two models are compared at a time, so with more than two services only some of them hear each dictation.
  const voice = listeners.length ? `Your voice goes to ${join(listeners, compared && listeners.length === 2 ? 'and' : 'or')}` : `Your voice stays on ${THIS_DEVICE}`;
  return { headline: `${voice}${text}`, detail: detail() };

  function detail(): string {
    if (compared) {
      return listeners.length === 1 ? `Compared with the model on ${THIS_DEVICE}.`
        : listeners.length === 2 ? 'Both count toward your bill or plan.' : 'Two are compared each time, and both count toward your bill or plan.';
    }
    if (also.length) return FASTEST_FIRST;
    const off = cleaners.length ? '' : cleanupDown ? ' Cleanup is not working.' : ' Cleanup is off.';
    if (!listeners.length) {
      const speechBackups = backups?.speech ?? [];
      const textBackups = backups?.cleanup ?? [];
      // Each step can fail on its own, so each names its own backups.
      const ifFails = [
        speechBackups.length && `If speech fails, your voice goes to ${join(speechBackups, 'or')}.`,
        !readers.length && textBackups.length && `If cleanup fails, the text goes to ${join(textBackups, 'or')}.`,
      ].filter(Boolean).join(' ');
      if (ifFails) return ifFails;
      if (readers.length) return readers.length > 1 ? FASTEST_FIRST : cost(readers[0]);
      return `Free, private and works offline.${off}`;
    }
    if (!text) return `${cost(listeners[0])}${off}`;
    return readers.length > 1 ? 'Cleanup starts with whichever has been fastest.'
      : `${providerDisplayLabel(listeners[0])}: ${lowerCost(listeners[0])}. ${providerDisplayLabel(readers[0])}: ${lowerCost(readers[0])}.`;
  }
}

function lowerCost(provider: ProviderId): string {
  return isLocalApp(provider) ? 'depends on the app' : (providerFacts(provider)?.cost ?? 'Billed by them').toLowerCase();
}

function cost(provider: ProviderId): string {
  const facts = providerFacts(provider);
  if (facts) return `${facts.cost}.`;
  const name = providerDisplayLabel(provider);
  return isLocalApp(provider) ? `${name} runs on ${THIS_DEVICE}. What it does with your words is up to that app.` : `${name} sets the price.`;
}
