/** Mirrors `update_status.rs` and `db_upgrade.rs`. */
type Phase = 'copying' | 'updating' | 'words' | 'search' | 'finishing';
type Progress = { phase: Phase; done: number; total: number };
type Failure = {
  kind: 'disk-full' | 'damaged' | 'busy' | 'newer' | 'other';
  detail: string;
  missingBytes: number | null;
  canRestore: boolean;
  copyIsIntact: boolean;
};
export type UpdateSnapshot = {
  stage: 'working' | 'done' | 'failed' | 'restored';
  progress: Progress | null;
  interrupted: boolean;
  failure: Failure | null;
  version: string;
  canOpenPrevious: boolean;
};

export const STEPS = ['Copy your data first', 'Move it to the new format', 'Get search ready'] as const;

export function currentStep(progress: Progress | null): number {
  switch (progress?.phase) {
    case 'updating':
    case 'words': return 1;
    case 'search':
    case 'finishing': return 2;
    default: return 0;
  }
}

/**
 * 0 to 1, or null for work that cannot be measured. The number of format
 * changes says nothing about how long they take, so it is not shown.
 */
export function stepShare(progress: Progress | null): number | null {
  if (!progress || progress.total <= 0 || progress.phase === 'updating') return null;
  return Math.min(1, Math.max(0, progress.done / progress.total));
}

function size(bytes: number): string {
  const megabytes = bytes / 1024 / 1024;
  return megabytes >= 1000 ? `${(Math.ceil(megabytes / 102.4) / 10).toFixed(1)} GB` : `${Math.max(1, Math.ceil(megabytes))} MB`;
}

export function failureText(failure: Failure, version: string): { title: string; text: string; safe: string } {
  const kept = failure.canRestore
    ? 'Your dictations are safe. A copy from before is on this computer.'
    : 'Your dictations are safe. Nothing in them was changed.';
  switch (failure.kind) {
    case 'disk-full': return {
      title: 'There is not enough free space',
      text: failure.missingBytes
        ? `Free up about ${size(failure.missingBytes)} on this drive, then try again.`
        : 'Free up some space on this drive, then try again.',
      safe: kept,
    };
    case 'busy': return {
      title: 'Another program is using your data',
      text: 'Close any other copy of Verenu and wait for backups to finish, then try again.',
      safe: kept,
    };
    case 'damaged': return {
      title: 'Part of your saved data cannot be read',
      text: failure.copyIsIntact
        ? 'You can go back to the copy made before the update. If that does not help either, start with an empty history. Verenu keeps the damaged file.'
        : 'It was already damaged before the update. You can start with an empty history. Verenu keeps the damaged file, so it can still be looked at.',
      safe: failure.copyIsIntact ? kept : 'Nothing was deleted.',
    };
    case 'newer': return {
      title: 'Your data is from a newer Verenu',
      text: `This is Verenu ${version}. A newer version saved your data, and this one cannot open it without risk. Install the newest version to carry on.`,
      safe: 'Your dictations are safe. This version did not touch them.',
    };
    default: return {
      title: 'Your data could not be updated',
      text: 'Something went wrong while moving it to the new format. Trying again often helps.',
      safe: kept,
    };
  }
}
