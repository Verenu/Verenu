import { classifyIpcError, extractIpcErrorMessage, formatSyncError, outdatedDevice } from '../../../errors';
import type { icons } from '../../../icons';
import { isAndroid } from '../../../platform';
import type { PairedDevice, SyncStatus } from '../../../syncStore.svelte';

/** ok: working. busy: working right now. quiet: nothing to do. warn and bad: the person should act. */
export type SyncTone = 'ok' | 'busy' | 'quiet' | 'warn' | 'bad';
export type NextStep = 'retry' | 'update' | 'remove';

export interface DeviceView {
  tone: SyncTone;
  /** A word or two, always shown beside the dot. */
  label: string;
  /** What probably happened and what to do. Only for warn and bad. */
  problem: { cause: string; next: string; step: NextStep; stepLabel: string } | null;
  /** The error as the backend reported it, for the technical detail. */
  raw: string;
}

export interface SyncSummary {
  tone: SyncTone;
  title: string;
  detail: string;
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

export function describeDevice(device: PairedDevice, now: number): DeviceView {
  const raw = device.error ? extractIpcErrorMessage(device.error) : '';
  const view = (tone: SyncTone, label: string, problem: DeviceView['problem'] = null): DeviceView => ({ tone, label, problem, raw });

  if (device.state === 'syncing') return view('busy', 'Syncing');
  if (device.state === 'connecting') return view('busy', 'Connecting');
  if (device.state === 'synced') return view('ok', 'In sync');

  const last = parseSyncTime(device.last_sync_at);
  const age = last === null ? null : now - last;
  const stale = age !== null && age >= STALE_AFTER_DAYS * DAY_MS;

  if (device.state === 'error' && device.error) {
    const { kind } = classifyIpcError(device.error);
    const outdated = outdatedDevice(raw);
    if (outdated === 'there') {
      return view('bad', 'Needs an update', {
        cause: `${device.name} has an older version of Verenu that cannot sync with this one.`,
        next: `Update Verenu on ${device.name}, then try again.`, ...RETRY,
      });
    }
    if (outdated) {
      return view('bad', 'Needs an update', {
        cause: outdated === 'here' ? `${device.name} has a newer version of Verenu that cannot sync with this one.` : `${device.name} or this device has a much older version of Verenu.`,
        next: outdated === 'here' ? 'Update Verenu on this device.' : 'Update Verenu on both devices.', step: 'update', stepLabel: 'Check for updates',
      });
    }
    if (/not paired|no paired devices|peer identity|certificate/i.test(raw)) {
      return view('bad', 'Not paired anymore', {
        cause: `${device.name} no longer recognizes this device. It may have been reset or removed there.`,
        next: 'Remove it, then pair again.', step: 'remove', stepLabel: 'Remove device',
      });
    }
    if (kind === 'storage-full') {
      return view('bad', 'Sync failed', { cause: 'There is not enough free storage to finish.', next: 'Free up space, then try again.', ...RETRY });
    }
    if (/could not (?:connect|reach)|no reachable|not visible|no connection candidates/i.test(raw)
      || kind === 'sync-connection' || kind === 'network' || kind === 'timeout') {
      if (stale) return view('warn', `Not seen for ${relativeTime(device.last_sync_at, now).replace(' ago', '')}`, staleProblem(device));
      // A closed laptop or a locked phone is normal, so it is not a problem on the first day.
      if (age !== null && age < DAY_MS) return view('quiet', 'Not reachable right now');
      return view('warn', 'Cannot be reached', {
        cause: age === null
          ? `${device.name} is paired, but the two devices have never connected. A firewall may be in the way.`
          : 'It is probably off, asleep, or on another network.',
        next: `Open Verenu on ${device.name} and put both on the same network.`, ...RETRY,
      });
    }
    return view('bad', 'Sync failed', { cause: formatSyncError(device.error), next: '', ...RETRY });
  }

  if (stale) return view('warn', `Not seen for ${relativeTime(device.last_sync_at, now).replace(' ago', '')}`, staleProblem(device));
  if (device.online) return view('ok', 'Connected');
  return view('quiet', last === null ? 'Waiting for the first sync' : 'Offline');
}

/** One short line for a list of devices, where the name is already on screen. */
export function shortState(device: PairedDevice, now: number): string {
  const { tone, label } = describeDevice(device, now);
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

export function needsAction(tone: SyncTone): boolean {
  return tone === 'warn' || tone === 'bad';
}

function newestSync(peers: readonly PairedDevice[], now: number): string {
  const newest = peers.reduce<PairedDevice | null>((best, peer) =>
    (parseSyncTime(peer.last_sync_at) ?? 0) > (parseSyncTime(best?.last_sync_at ?? null) ?? 0) ? peer : best, null);
  return newest ? `Last synced ${relativeTime(newest.last_sync_at, now)}.` : '';
}

/** One plain answer to "is sync working?" for the top of the page. */
export function summarize(status: SyncStatus | null, now: number, hasNetwork = true): SyncSummary {
  if (!status) return { tone: 'bad', title: 'Sync is not available', detail: 'Verenu could not read its sync status. Restart Verenu and check again.' };
  if (!status.listener_active) {
    return {
      tone: 'bad', title: 'Sync is not running on this device',
      detail: formatSyncError(status.last_error_hint ?? (isAndroid ? 'Close Verenu and open it again.' : 'Restart Verenu and check that your system keyring is unlocked.')),
    };
  }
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
