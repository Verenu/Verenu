import { customProvider } from '../../customProviders.svelte';
import { isAndroid } from '../../platform';
import type { ProviderId } from '../../settings';
import { providerDisplayLabel } from './models';

export const THIS_DEVICE = isAndroid ? 'this phone' : 'this computer';

/** What does a step, as a name on its own: a service, or this device for the models Verenu runs itself. */
export function doerName(provider: ProviderId): string {
  return provider === 'local' ? THIS_DEVICE.replace(/^t/, 'T') : providerDisplayLabel(provider);
}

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

/** Every service that may hear a dictation, when speech is not left to the main model alone. */
export type SharedSpeech = { providers: ProviderId[]; how: 'fastest' | 'compared' };

/** The services outside this device that hear a dictation besides, or instead of, the main one. Empty when the main one says it all. */
export function alsoHeardBy(speech: ProviderId, shared: SharedSpeech | null): ProviderId[] {
  const away = shared?.providers.filter(provider => !runsHere(provider)) ?? [];
  return away.length > 1 || runsHere(speech) ? away : [];
}

export function join(providers: ProviderId[], word: 'and' | 'or'): string {
  const names = providers.map(providerDisplayLabel);
  return names.length > 1 ? `${names.slice(0, -1).join(', ')} ${word} ${names[names.length - 1]}` : names[0];
}

/** Where one step happens, in two words, and what that means for the voice or the text. */
export type StepRoute = { place: 'here' | 'online' | 'app'; lead: string; text: string };

/** The service that was chosen gets it first and turns it down every time, so it is still sent there. */
export function refusedRoute(chosen: ProviderId, instead: ProviderId | null): StepRoute {
  const refused = `${providerDisplayLabel(chosen)} does not accept your key`;
  if (!instead) return { place: 'online', lead: 'Skipped for now.', text: `${refused}, so your words are typed as you said them.` };
  if (!runsHere(instead)) return { place: 'online', lead: 'Online.', text: `${refused}, so ${providerDisplayLabel(instead)} does it for now.` };
  return { place: 'here', lead: `On ${THIS_DEVICE} for now.`, text: `${providerDisplayLabel(chosen)} is asked first, but does not accept your key.` };
}

/**
 * Where one step sends what it gets, worked out from everything that may do it, so it never promises more privacy than
 * there is. `awayBackups` are the services outside this device that take over when that fails, `forNow` is for a service
 * that fills in, and `merges` for a step that only makes one text of two.
 */
export function stepRoute(what: 'voice' | 'text', receivers: ProviderId[], { compared = false, awayBackups = [], forNow = false, merges = false }: {
  compared?: boolean; awayBackups?: ProviderId[]; forNow?: boolean; merges?: boolean;
} = {}): StepRoute {
  const subject = what === 'voice' ? 'Your voice' : 'The text';
  const end = `${merges ? ' to be merged' : ''}${forNow ? ' for now' : ''}`;
  const away = receivers.filter(provider => !runsHere(provider));
  const others = awayBackups.filter(provider => !receivers.includes(provider));
  const ifThatFails = (backups: ProviderId[]) => (backups.length ? ` If that fails, it goes to ${join(backups, 'or')}.` : '');
  if (!away.length) return { place: 'here', lead: `On ${THIS_DEVICE}.`, text: `${subject} stays here${end}.${ifThatFails(others)}` };
  // Two models are compared at a time, so with more than two services only some of them hear each dictation.
  const to = compared && away.length === 2 ? `both ${join(away, 'and')}` : join(away, 'or');
  const also = compared && away.length === 1 && receivers.some(runsHere) ? `, to compare with ${THIS_DEVICE}` : '';
  const text = `${subject} goes to ${to}${also}${end}`;
  if (away.every(isLocalApp)) return { place: 'app', lead: `Another app on ${THIS_DEVICE}.`, text: `${text}.${ifThatFails(others.filter(provider => !isLocalApp(provider)))}` };
  // It is online either way, and the list of backups beside it names them.
  return { place: 'online', lead: 'Online.', text: `${text}${others.length && !end && !also ? ', or to a backup if that fails' : ''}.` };
}
