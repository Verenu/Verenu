import { describe, expect, it } from 'vitest';
import { formatIpcError } from './errors';
import { wasUpdated } from './updateFlow.svelte';
import { currentStep, failureText, stepShare } from './updateStatus';

describe('wasUpdated', () => {
  it('greets once per new version', () => {
    expect(wasUpdated('0.21.0', '0.22.0', true)).toBe(true);
    expect(wasUpdated('0.22.0', '0.22.0', true)).toBe(false);
    expect(wasUpdated('0.22.0-nightly.1', '0.22.0-nightly.2', true)).toBe(true);
    expect(wasUpdated('0.9.0', '0.10.0', true)).toBe(true);
  });
  it('greets an existing user whose old version saved nothing, but not a new install', () => {
    expect(wasUpdated(null, '0.22.0', true)).toBe(true);
    expect(wasUpdated(null, '0.22.0', false)).toBe(false);
  });
  it('does not call an older version an update', () => {
    expect(wasUpdated('0.23.0', '0.22.0', true)).toBe(false);
  });
});

describe('update status page', () => {
  it('follows the database work and measures only what it can', () => {
    expect(currentStep(null)).toBe(0);
    expect(currentStep({ phase: 'words', done: 1, total: 4 })).toBe(1);
    expect(stepShare({ phase: 'words', done: 1, total: 4 })).toBe(0.25);
    expect(stepShare({ phase: 'updating', done: 5, total: 10 })).toBeNull();
    expect(stepShare({ phase: 'search', done: 0, total: 0 })).toBeNull();
  });
  it('says how much space is missing', () => {
    const failure = { kind: 'disk-full' as const, detail: 'x', missingBytes: 1.5 * 1024 ** 3, canRestore: false, copyIsIntact: false };
    expect(failureText(failure, '1').text).toContain('1.5 GB');
    expect(failureText({ ...failure, missingBytes: 10 }, '1').text).toContain('1 MB');
  });
  it('promises a copy only when there is one', () => {
    const failure = { kind: 'other' as const, detail: 'x', missingBytes: null, canRestore: false, copyIsIntact: false };
    expect(failureText(failure, '1').safe).not.toContain('copy');
    expect(failureText({ ...failure, canRestore: true }, '1').safe).toContain('copy');
  });
});

it('install errors reach the user in the words the installer chose', () => {
  for (const message of [
    'The update was cancelled at the password prompt. Nothing changed, and you can try again.',
    'The password was not accepted, or no password prompt could open. Nothing changed. Try again, or update Verenu with your package manager.',
    'Another package is being installed right now. Nothing changed. Wait for it to finish, then try again.',
    'Pacman could not install the update. Your current version keeps running. Check free disk space and try again.',
  ]) expect(formatIpcError(message)).toBe(message);
});
