import { describe, expect, it } from 'vitest';
import type { PairedDevice, SyncStatus } from '../../../syncStore.svelte';
import { describeDevice, deviceIcon, relativeTime, shortState, summarize } from './deviceState';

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
  it('treats a device that went to sleep today as normal', () => {
    expect(describeDevice(peer({ state: 'error', error: UNREACHABLE, online: false }), NOW)).toMatchObject({ tone: 'quiet', problem: null, raw: UNREACHABLE });
  });
  it('names the device and one next step when it stays unreachable', () => {
    const view = describeDevice(peer({ state: 'error', error: UNREACHABLE, last_sync_at: ago(50) }), NOW);
    expect(view).toMatchObject({ tone: 'warn', problem: { step: 'retry' } });
    expect(view.problem?.next).toContain('Work laptop');
  });
  it('points at a firewall when paired devices never connected', () => {
    expect(describeDevice(peer({ state: 'error', error: UNREACHABLE, last_sync_at: null }), NOW).problem?.cause).toContain('firewall');
  });
  it('separates version, pairing, and unknown failures', () => {
    const step = (error: string) => describeDevice(peer({ state: 'error', error }), NOW).problem?.step;
    expect(step('Verenu on this device is too old to sync with the other one.')).toBe('update');
    expect(step('peer runs sync protocol v3 but this device speaks v4')).toBe('update');
    // This device cannot update the other one, so it offers another try.
    expect(step('Verenu on the other device is too old to sync with this one.')).toBe('retry');
    expect(step('peer identity does not match the paired certificate')).toBe('remove');
    expect(step('Something unusual')).toBe('retry');
  });
  it('offers removal for a device that has been gone for weeks, whatever the last state was', () => {
    for (const device of [peer({ state: 'offline', online: false, last_sync_at: ago(24 * 35) }), peer({ state: 'error', error: UNREACHABLE, last_sync_at: ago(24 * 35) })]) {
      expect(describeDevice(device, NOW)).toMatchObject({ tone: 'warn', label: 'Not seen for 5 weeks', problem: { step: 'remove' } });
    }
  });
});

describe('shortState', () => {
  it('says when a device last synced, and leaves the reason to its page', () => {
    expect(shortState(peer({ state: 'synced', last_sync_at: ago(0.05) }), NOW)).toBe('Synced 3 min ago');
    expect(shortState(peer({ state: 'error', error: 'Could not reach this device.', last_sync_at: ago(4) }), NOW)).toBe('Offline, synced 4 hours ago');
    expect(shortState(peer({ state: 'error', error: 'Could not reach this device.', last_sync_at: ago(72) }), NOW)).toBe('Cannot be reached');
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
