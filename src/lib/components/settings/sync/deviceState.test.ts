import { describe, expect, it } from 'vitest';
import type { Introduction, PairedDevice, SyncReason, SyncStatus } from '../../../syncStore.svelte';
import { describeCatchUp, describeDevice, describeLink, deviceIcon, relativeTime, shortState, summarize } from './deviceState';

const NOW = Date.UTC(2026, 5, 15, 12);
const ago = (hours: number) => new Date(NOW - hours * 3_600_000).toISOString();
const peer = (over: Partial<PairedDevice> = {}): PairedDevice => ({
  uuid: 'p', name: 'Work laptop', added_at: null, last_sync_at: ago(1), state: 'synced', error: null, online: true, ...over,
});
const status = (peers: PairedDevice[], over: Partial<SyncStatus> = {}): SyncStatus => ({
  this_device: { uuid: 'me', name: 'Studio PC' }, listener_active: true, pairing: null, discovered: [], peers, last_error_hint: null, ...over,
});
const UNREACHABLE = 'Could not connect to Work laptop at 10.0.0.4:48211: timed out. A firewall or network rule may be blocking TCP port 48211.';

describe('relativeTime', () => {
  it('reads SQLite timestamps as UTC and moves to weeks for old ones', () => {
    expect(relativeTime('2026-06-15 11:57:00', NOW)).toBe('3 min ago');
    expect(relativeTime(ago(24 * 35), NOW)).toBe('5 weeks ago');
    expect(relativeTime(null, NOW)).toBe('never');
    expect(relativeTime('not a date', NOW)).toBe('never');
  });
});

describe('describeDevice', () => {
  it('treats a device that is away as normal and says only what is known', () => {
    const away = (reason: SyncReason) => describeDevice(peer({ state: 'offline', reason, error: UNREACHABLE, online: false, last_sync_at: ago(50) }), NOW);
    expect(away('offline')).toMatchObject({ tone: 'quiet', problem: null, raw: UNREACHABLE });
    expect(away('not_open').note).toContain('Verenu does not answer there');
    expect(away('no_answer').note).toMatch(/asleep.*firewall.*cannot tell/);
  });
  it('points at the network when paired devices never connected', () => {
    expect(describeDevice(peer({ state: 'offline', reason: 'no_answer', error: UNREACHABLE, last_sync_at: null }), NOW)).toMatchObject({ tone: 'warn', problem: { step: 'retry' } });
  });
  it('gives every failure a message and one step, whatever the error text says', () => {
    const steps: Partial<Record<SyncReason, string>> = {
      not_recognized: 'pair', key_changed: 'pair', key_missing: 'pair', update_there: 'retry', update_here: 'update', update_both: 'update',
      storage_full: 'retry', local_network: 'retry', blocked: 'retry', interrupted: 'retry', other: 'retry',
    };
    for (const [reason, step] of Object.entries(steps)) {
      const { problem, label } = describeDevice(peer({ state: 'error', reason: reason as SyncReason, error: 'storage full, not paired, too old' }), NOW);
      expect(problem?.step, reason).toBe(step);
      expect(problem?.cause, reason).toBeTruthy();
      if (step === 'pair') expect(problem?.next).toContain('Everything already synced stays.');
      if (reason !== 'other') expect(label).not.toBe('Sync failed');
    }
  });
  it('offers removal for a device that has been gone for weeks, whatever the last state was', () => {
    for (const device of [peer({ state: 'offline', online: false, last_sync_at: ago(24 * 35) }), peer({ state: 'offline', reason: 'no_answer', error: UNREACHABLE, last_sync_at: ago(24 * 35) })]) {
      expect(describeDevice(device, NOW)).toMatchObject({ tone: 'warn', label: 'Not seen for 5 weeks', problem: { step: 'remove' } });
    }
  });
});

describe('shortState', () => {
  it('says when a device last synced, and leaves the reason to its page', () => {
    expect(shortState(peer({ state: 'synced', last_sync_at: ago(0.05) }), NOW)).toBe('Synced 3 min ago');
    expect(shortState(peer({ state: 'offline', reason: 'offline', last_sync_at: ago(4) }), NOW)).toBe('Offline, synced 4 hours ago');
    expect(shortState(peer({ state: 'error', reason: 'key_changed', last_sync_at: ago(72) }), NOW)).toBe('Needs pairing');
    expect(shortState(peer({ state: 'syncing' }), NOW)).toBe('Syncing');
    expect(shortState(peer({ state: 'idle', last_sync_at: null, online: false }), NOW)).toBe('Waiting for the first sync');
  });
});

describe('summarize', () => {
  it('answers each overall state', () => {
    const offline = peer({ uuid: 'q', name: 'Pixel', state: 'offline', online: false });
    const failed = peer({ uuid: 'r', state: 'error', error: 'Something unusual' });
    expect(summarize(null, NOW).tone).toBe('bad');
    expect(summarize(status([], { listener_active: false }), NOW).title).toBe('Sync is not running on this device');
    expect(summarize(status([peer()], { listener_active: false, problem: 'key_unreadable' }), NOW)).toMatchObject({ detail: expect.stringContaining('Your devices stay paired.'), retry: 'Try again' });
    expect(summarize(status([peer()], { listener_active: false, problem: 'key_missing' }), NOW)).toMatchObject({ detail: expect.stringContaining('Pair again on Work laptop') });
    expect(summarize(status([]), NOW).title).toBe('No other devices yet');
    expect(summarize(status([peer()]), NOW)).toEqual({ tone: 'ok', title: 'Everything is in sync', detail: 'Last synced 1 hour ago.' });
    expect(summarize(status([peer(), offline]), NOW).detail).toContain('Pixel catches up');
    expect(summarize(status([offline]), NOW)).toMatchObject({ tone: 'quiet', title: 'Waiting for Pixel' });
    expect(summarize(status([failed]), NOW).title).toBe('Work laptop is not syncing');
    expect(summarize(status([peer(), failed]), NOW).title).toBe('1 of 2 devices is not syncing');
    expect(summarize(status([peer({ state: 'syncing' }), offline]), NOW).title).toBe('Syncing with Work laptop');
    expect(summarize(status([offline]), NOW, false).title).toBe('This device has no network');
  });
});

describe('deviceIcon', () => {
  it('guesses from common names and falls back', () => {
    expect([deviceIcon('Pixel Fold'), deviceIcon('MacBook Air'), deviceIcon('Studio PC'), deviceIcon('Jo')]).toEqual(['phone', 'laptop', 'monitor', 'devices']);
  });
});

describe('devices linked through another one', () => {
  const introduced = (over: Partial<PairedDevice> = {}) => describeDevice(peer({ introduced_by: 'Studio PC', last_sync_at: null, state: 'offline', online: false, ...over }), NOW);
  it('waits for the first contact, and says so when there is no direct way', () => {
    expect(introduced()).toMatchObject({ tone: 'quiet', label: 'Waiting for the first contact' });
    expect(introduced({ state: 'offline', reason: 'not_recognized' }).tone).toBe('quiet');
    const stuck = introduced({ reason: 'no_answer' });
    expect(stuck).toMatchObject({ tone: 'warn', problem: { step: 'retry' } });
    expect(stuck.problem?.cause).toMatch(/through Studio PC.*cannot reach each other directly.*Nothing syncs/);
  });
  it('names the device in the middle and offers one step in every state', () => {
    const link = (state: Introduction['state']) => describeLink({ uuid: 'p', name: 'Fold', via: 'Studio PC', state, quiet: false });
    for (const state of ['known', 'asks', 'asked', 'answered', 'gone', 'full'] as const) expect(link(state).text).toContain('Studio PC');
    expect((['known', 'asks', 'asked', 'answered', 'declined', 'expired', 'gone', 'full', 'unmet'] as const).map((state) => link(state).action))
      .toEqual(['Link', 'Link', null, null, 'Ask again', 'Ask again', null, 'Ask again', 'Ask again']);
  });
});

describe('describeCatchUp', () => {
  const catching = (over: Partial<PairedDevice>, percent: number | null = 43, records = 7900, done = false) =>
    describeCatchUp(peer({ state: 'syncing', catch_up: { percent, records, done }, ...over }), NOW);
  it('says how much is done, or honestly that nobody knows', () => {
    expect(describeCatchUp(peer(), NOW)).toBeNull();
    expect(catching({})).toMatchObject({ value: 0.43, text: 'More to sync than normal. 43% done, 7,900 changes left.', paused: false });
    expect(catching({}, 99, 0)?.text).toBe('More to sync than normal. 99% done.');
    expect(catching({}, null, 5400)).toMatchObject({ value: null, text: 'More to sync than normal. 5,400 changes so far.' });
    expect(catching({ state: 'synced' }, 100, 0, true)).toMatchObject({ value: 1, done: true, text: 'All caught up' });
  });
  it('waits for a device that is away, and leaves a failure to its own explanation', () => {
    const away = { state: 'offline', reason: 'offline', online: false, last_sync_at: null } as const;
    expect(catching(away)).toMatchObject({ paused: true, text: 'Stopped at 43%. Goes on by itself when Work laptop is back.' });
    expect(describeDevice(peer({ ...away, catch_up: { percent: 43, records: 5, done: false } }), NOW).tone).toBe('quiet');
    expect(catching({ state: 'error', reason: 'interrupted', error: 'x' })).toBeNull();
  });
  it('names the state in the device list', () => {
    expect(shortState(peer({ state: 'syncing', catch_up: { percent: 7, records: 9000, done: false } }), NOW)).toBe('Catching up, 7%');
    expect(describeDevice(peer({ state: 'synced', catch_up: { percent: 7, records: 9000, done: false } }), NOW)).toMatchObject({ tone: 'busy', label: 'Catching up' });
    expect(describeDevice(peer({ state: 'synced', catch_up: { percent: 100, records: 0, done: true } }), NOW).label).toBe('In sync');
  });
});
