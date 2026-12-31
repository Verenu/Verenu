import { extractIpcErrorMessage, formatSyncError } from '../../../errors';
import type { icons } from '../../../icons';
import { isAndroid, isLinuxDesktop, isMac, isWindows } from '../../../platform';
import { LET_OTHERS_MUTE_LABEL, OLD_LABEL } from '../../../syncMutingSetting.svelte';
import type { Introduction, PairedDevice, SyncReason, SyncStatus } from '../../../syncStore.svelte';

/** ok: working. busy: working right now. quiet: nothing to do. warn and bad: the person should act. */
export type SyncTone = 'ok' | 'busy' | 'quiet' | 'warn' | 'bad';
export type NextStep = 'retry' | 'update' | 'remove' | 'pair';

export interface DeviceView {
  tone: SyncTone;
  /** A word or two, always shown beside the dot. */
  label: string;
  /** What probably happened and what to do. Only for warn and bad. */
  problem: { cause: string; next: string; step: NextStep; stepLabel: string } | null;
  /** Why a quiet device is quiet. An answer for someone who asked it to sync. */
  note: string;
  /** The error as the backend reported it, for the technical detail. */
  raw: string;
}

export interface SyncSummary {
  tone: SyncTone;
  title: string;
  detail: string;
  /** Something to press, when sync itself is not running. */
  retry?: string;
}

const DAY_MS = 86_400_000;
export const STALE_AFTER_DAYS = 14;

export function parseSyncTime(value: string | null): number | null {
  if (!value) return null;
  const withT = value.includes('T') ? value : value.replace(' ', 'T');
  const time = new Date(/(?:Z|[+-]\d{2}:?\d{2})$/.test(withT) ? withT : `${withT}Z`).getTime();
  return Number.isNaN(time) ? null : time;
}

export function relativeTime(value: string | null, now: number): string {
  const time = parseSyncTime(value);
  if (time === null) return 'never';
  const seconds = Math.max(0, Math.round((now - time) / 1000));
  if (seconds < 45) return 'just now';
  if (seconds < 90) return '1 min ago';
  if (seconds < 3600) return `${Math.round(seconds / 60)} min ago`;
  if (seconds < 5400) return '1 hour ago';
  if (seconds < 86_400) return `${Math.round(seconds / 3600)} hours ago`;
  const days = Math.round(seconds / 86_400);
  if (days === 1) return 'yesterday';
  if (days < STALE_AFTER_DAYS) return `${days} days ago`;
  if (days < 60) return `${Math.round(days / 7)} weeks ago`;
  return `${Math.round(days / 30)} months ago`;
}

/** Verenu does not know a device's platform, so read it from the name people and systems give it. */
export function deviceIcon(name: string): keyof typeof icons {
  if (/phone|pixel|galaxy|oneplus|xperia|redmi|xiaomi|nothing|moto|android|fold\b|flip\b/i.test(name)) return 'phone';
  if (/laptop|notebook|macbook|thinkpad|framework|xps|zenbook|surface|chromebook/i.test(name)) return 'laptop';
  if (/\bpc\b|desktop|imac|mac ?mini|mac ?studio|studio|tower|workstation|server/i.test(name)) return 'monitor';
  return 'devices';
}

const RETRY = { step: 'retry', stepLabel: 'Try again' } as const;
const PAIR = { step: 'pair', stepLabel: 'Pair again' } as const;
const KEEPS = 'Everything already synced stays.';

type Explained = { tone: SyncTone; label: string; problem: DeviceView['problem'] };

/** Failures, with the steps that fix them. */
function explain(reason: SyncReason | null | undefined, name: string, error: string): Explained {
  const bad = (label: string, problem: DeviceView['problem']): Explained => ({ tone: 'bad', label, problem });
  switch (reason) {
    case 'not_recognized': return bad('Needs pairing', { cause: `${name} no longer recognizes this device. It was removed there, or one of the two got a new key.`, next: `Pair them again. ${KEEPS}`, ...PAIR });
    case 'key_changed': return bad('Needs pairing', { cause: `${name} has a new key, so this device cannot be sure it is the same one.`, next: `If you reset or reinstalled Verenu there, pair again. ${KEEPS}`, ...PAIR });
    case 'key_missing': return bad('Needs pairing', { cause: `This device lost its key, so ${name} no longer recognizes it.`, next: `Pair them again. ${KEEPS}`, ...PAIR });
    case 'update_there': return bad('Needs an update', { cause: `${name} has an older version of Verenu that cannot sync with this one.`, next: `Update Verenu on ${name}, then try again.`, ...RETRY });
    case 'update_here': return bad('Needs an update', { cause: `${name} has a newer version of Verenu that cannot sync with this one.`, next: 'Update Verenu on this device.', step: 'update', stepLabel: 'Check for updates' });
    case 'update_both': return bad('Needs an update', { cause: `${name} or this device has a much older version of Verenu.`, next: 'Update Verenu on both devices.', step: 'update', stepLabel: 'Check for updates' });
    case 'storage_full': return bad('Storage is full', { cause: 'There is not enough free storage on this device to finish.', next: 'Free up space, then try again.', ...RETRY });
    case 'local_network': return bad('Blocked by macOS', { cause: 'macOS does not let Verenu use your local network.', next: 'Open System Settings > Privacy & Security > Local Network and turn on Verenu. If it is already on, turn it off and on again.', ...RETRY });
    case 'blocked': return bad('Blocked by a firewall', { cause: 'A firewall on this device stopped the connection.', next: 'Allow Verenu in it, then try again.', ...RETRY });
    case 'interrupted': return { tone: 'warn', label: 'Interrupted', problem: { cause: `The connection to ${name} broke off.`, next: 'Verenu keeps trying and continues where it stopped.', ...RETRY } };
    default: return bad('Sync failed', { cause: formatSyncError(error), next: '', ...RETRY });
  }
}

/** Not a failure: the other device is not there right now. Says only what is known. */
function whereabouts(reason: SyncReason | null | undefined, name: string): string {
  if (reason === 'not_open') return `${name} is on, but Verenu does not answer there. Open Verenu on ${name}. If it is open, a firewall there may be blocking it.`;
  if (reason === 'no_answer') return `${name} does not answer. It may be asleep or on another network, or a firewall may be blocking it. Verenu cannot tell which from here.`;
  return `${name} cannot be reached right now. It is probably off, asleep, or on another network. It catches up when Verenu is open there.`;
}

export function describeDevice(device: PairedDevice, now: number): DeviceView {
  const raw = device.error ? extractIpcErrorMessage(device.error) : '';
  const view = (tone: SyncTone, label: string, problem: DeviceView['problem'] = null, note = ''): DeviceView => ({ tone, label, problem, note, raw });

  const catching = !!device.catch_up && !device.catch_up.done;
  if (device.state === 'syncing' || (catching && device.state === 'synced')) return view('busy', catching ? 'Catching up' : 'Syncing');
  if (device.state === 'connecting') return view('busy', 'Connecting');
  if (device.state === 'synced') return view('ok', 'In sync');
  if (device.state === 'error') {
    const { tone, label, problem } = explain(device.reason, device.name, device.error ?? '');
    return view(tone, label, problem);
  }

  const last = parseSyncTime(device.last_sync_at);
  if (device.introduced_by && last === null && !device.online) return firstMeeting(device, device.introduced_by, view);
  if (last !== null && now - last >= STALE_AFTER_DAYS * DAY_MS) return view('warn', `Not seen for ${relativeTime(device.last_sync_at, now).replace(' ago', '')}`, staleProblem(device));
  if (device.reason) {
    const note = whereabouts(device.reason, device.name);
    // Two devices that never got through to each other need a look at the network.
    if (last === null && !device.catch_up) return view('warn', 'Never connected', { cause: note, next: 'Check that both are on the same network and that no firewall blocks Verenu.', ...RETRY });
    return view('quiet', device.reason === 'not_open' ? 'Verenu is not open there' : 'Not reachable right now', null, note);
  }
  if (device.online) return view('ok', 'Connected');
  return view('quiet', last === null && !device.catch_up ? 'Waiting for the first sync' : 'Offline');
}

export interface CatchUpView {
  /** From 0 to 1, or `null` while nobody knows how much there is. */
  value: number | null;
  /** Without a percent, where only a word or two fit. */
  short: string;
  text: string;
  done: boolean;
  /** The other device is away. It goes on by itself. */
  paused: boolean;
}

/** A sync that is much bigger than normal. A failure has its own explanation and hides it. */
export function describeCatchUp(device: PairedDevice, now: number): CatchUpView | null {
  const { catch_up: state, name } = device;
  if (!state || needsAction(describeDevice(device, now).tone)) return null;
  if (state.done) return { value: 1, short: 'Caught up', text: 'All caught up', done: true, paused: false };
  const count = `${state.records.toLocaleString('en-US')} ${state.records === 1 ? 'change' : 'changes'}`;
  const share = state.percent === null ? '' : `${state.percent}%`;
  if (device.state === 'offline') {
    return { value: null, short: '', text: `Stopped ${share ? `at ${share}` : `after ${count}`}. Goes on by itself when ${name} is back.`, done: false, paused: true };
  }
  if (!share) return { value: null, short: 'Catching up', text: `More to sync than normal. ${count} so far.`, done: false, paused: false };
  // A device can have a little more than it said.
  return { value: state.percent! / 100, short: `Catching up, ${share}`, text: `More to sync than normal. ${share} done${state.records ? `, ${count} left` : ''}.`, done: false, paused: false };
}

/** Linked through another device, which only passes on how to find each other and no data. */
function firstMeeting(device: PairedDevice, via: string, view: (tone: SyncTone, label: string, problem?: DeviceView['problem'], note?: string) => DeviceView): DeviceView {
  // The other one may still have to hear that both said yes, and does not recognize this one before.
  if (!device.reason || device.reason === 'not_recognized') return view('quiet', 'Waiting for the first contact', null, `${device.name} was linked through ${via}. They sync once both are open and reach each other directly.`);
  return view('warn', 'No direct connection yet', {
    cause: `${device.name} was linked through ${via}, but the two devices cannot reach each other directly. Nothing syncs between them until they can.`,
    next: 'Open Verenu on both, on the same network or with Tailscale on both.', ...RETRY,
  });
}

export interface LinkView {
  text: string;
  /** What to press, if anything can be done here. */
  action: 'Link' | 'Ask again' | null;
  /** What the close button does. */
  dismiss: string;
  failed: boolean;
}

/** A device that could be linked through one that both know. */
export function describeLink({ name, via, state }: Introduction): LinkView {
  const middle = via || 'another device';
  const ended = (text: string, action: LinkView['action'] = 'Ask again'): LinkView => ({ text, action, dismiss: `Dismiss ${name}`, failed: true });
  switch (state) {
    case 'asks': return { text: `Wants to link with this device, through ${middle}`, action: 'Link', dismiss: `Don't link with ${name}`, failed: false };
    case 'asked': return { text: `Asked through ${middle}. Choose Link on ${name} within 7 days.`, action: null, dismiss: `Cancel the request to ${name}`, failed: false };
    case 'answered': return { text: `You said yes. ${middle} links the two when it is online.`, action: null, dismiss: `Don't link with ${name}`, failed: false };
    case 'declined': return ended('The other device said no.');
    case 'expired': return ended('Nobody answered within 7 days.');
    case 'gone': return ended(`${middle} can no longer link the two.`, null);
    case 'full': return ended(`${middle} has too many requests waiting. Try again later.`);
    case 'unmet': return ended('The two never reached each other directly within 7 days, so the link ended.');
    default: return { text: `Known through ${middle}`, action: 'Link', dismiss: `Don't suggest ${name}`, failed: false };
  }
}

/** One short line for a list of devices, where the name is already on screen. */
export function shortState(device: PairedDevice, now: number): string {
  const { tone, label } = describeDevice(device, now);
  const catchUp = describeCatchUp(device, now)?.short;
  if (catchUp) return catchUp;
  if (tone === 'busy' || needsAction(tone) || !parseSyncTime(device.last_sync_at)) return label;
  const synced = `synced ${relativeTime(device.last_sync_at, now)}`;
  return tone === 'ok' ? synced[0].toUpperCase() + synced.slice(1) : `Offline, ${synced}`;
}

function staleProblem(device: PairedDevice): DeviceView['problem'] {
  return {
    cause: `Open Verenu on ${device.name} to catch it up.`,
    next: 'If you no longer use it, remove it.', step: 'remove', stepLabel: 'Remove device',
  };
}

/** Shown while this device wants to silence the others. `device` said no the last time it was asked. */
export const REFUSES_MUTE = 'Does not let this device silence it';

/** Older versions have one setting for both directions, under the other name. */
export function howToAllowMute(name: string): string {
  return `On ${name}, open Settings > Sync and turn on "${LET_OTHERS_MUTE_LABEL}". Older versions call it "${OLD_LABEL}". Verenu checks again the next time you dictate.`;
}

export function needsAction(tone: SyncTone): boolean {
  return tone === 'warn' || tone === 'bad';
}

function newestSync(peers: readonly PairedDevice[], now: number): string {
  const newest = peers.reduce<PairedDevice | null>((best, peer) =>
    (parseSyncTime(peer.last_sync_at) ?? 0) > (parseSyncTime(best?.last_sync_at ?? null) ?? 0) ? peer : best, null);
  return newest ? `Last synced ${relativeTime(newest.last_sync_at, now)}.` : '';
}

function notRunning({ problem, last_error_hint, peers }: SyncStatus): SyncSummary {
  if (problem === 'key_unreadable') {
    const how = isMac ? 'If macOS asks about a password or the Keychain, choose Always Allow. If it does not ask, choose Try again, or restart Verenu.'
      : isWindows ? 'Sign out of Windows and in again, then choose Try again.'
      : isLinuxDesktop ? 'Check that Verenu may read its own data folder, then choose Try again.'
      : 'Close Verenu and open it again.';
    return { tone: 'bad', title: "Verenu can't read this device's key", detail: `Sync waits until it can. ${peers.length ? 'Your devices stay paired. ' : ''}${how}`, retry: 'Try again' };
  }
  if (problem === 'key_missing') return { tone: 'bad', title: 'This device needs to be paired again', detail: `Its key is gone, so your other devices no longer recognize it. Choose Pair again on ${peers.length === 1 ? peers[0].name : 'a device'}. ${KEEPS}` };
  return {
    tone: 'bad', title: 'Sync is not running on this device',
    detail: problem ? 'Verenu could not start it and keeps trying. If this stays, restart Verenu.'
      : formatSyncError(last_error_hint ?? (isAndroid ? 'Close Verenu and open it again.' : 'Restart Verenu and check that your system keyring is unlocked.')),
    retry: problem ? 'Try again' : undefined,
  };
}

/** One plain answer to "is sync working?" for the top of the page. */
export function summarize(status: SyncStatus | null, now: number, hasNetwork = true): SyncSummary {
  if (!status) return { tone: 'bad', title: 'Sync is not available', detail: 'Verenu could not read its sync status. Restart Verenu and check again.' };
  if (!status.listener_active) return notRunning(status);
  const { peers } = status;
  if (!peers.length) return { tone: 'quiet', title: 'No other devices yet', detail: 'Pair one and both stay up to date on their own.' };

  const views = peers.map((peer) => ({ peer, view: describeDevice(peer, now) }));
  const busy = views.filter(({ view }) => view.tone === 'busy');
  const working = views.filter(({ view }) => view.tone === 'ok' || view.tone === 'busy');
  const problems = views.filter(({ view }) => needsAction(view.tone));
  const quiet = views.filter(({ view }) => view.tone === 'quiet');
  const last = newestSync(peers, now);

  if (!hasNetwork && !working.length) {
    return { tone: 'warn', title: 'This device has no network', detail: `Connect to Wi-Fi or a cable and sync continues on its own. ${last}`.trim() };
  }
  if (problems.length) {
    const title = peers.length === 1
      ? `${problems[0].peer.name} is not syncing`
      : problems.length === 1
        ? `1 of ${peers.length} devices is not syncing`
        : `${problems.length} of ${peers.length} devices are not syncing`;
    return { tone: problems.some(({ view }) => view.tone === 'bad') ? 'bad' : 'warn', title, detail: last };
  }
  if (busy.length) return { tone: 'busy', title: busy.length === 1 ? `Syncing with ${busy[0].peer.name}` : `Syncing with ${busy.length} devices`, detail: last };
  if (!working.length) {
    return {
      tone: 'quiet',
      title: peers.length === 1 ? `Waiting for ${peers[0].name}` : 'Waiting for your other devices',
      detail: `Changes sync when Verenu is open there. ${last}`.trim(),
    };
  }
  if (quiet.length) {
    return {
      tone: 'ok', title: 'Sync is working',
      detail: `${last} ${quiet.length === 1 ? `${quiet[0].peer.name} catches up` : `${quiet.length} offline devices catch up`} when Verenu is open there.`.trim(),
    };
  }
  return { tone: 'ok', title: 'Everything is in sync', detail: last };
}
