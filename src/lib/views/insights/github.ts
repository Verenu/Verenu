import type { InsightsDay } from './types';

export interface GithubSnapshot {
  /** `signed_in` includes private contributions, and only exists on a device where somebody signed in. */
  source: 'contributions' | 'signed_in' | 'public_commits';
  username: string;
  fetched_at: number;
  start_day: string;
  end_day: string;
  utc_offset: number;
  complete: boolean;
  daily: Array<{ day: string; commits: number | null }>;
  warning: string | null;
}

export function activityLabel(snapshot: GithubSnapshot): string {
  return snapshot.source === 'public_commits' ? 'Public commits' : 'Contributions';
}

export function activityDescription(count: number | null | undefined, snapshot: GithubSnapshot): string {
  if (count === null || count === undefined) {
    return snapshot.source === 'public_commits' ? 'Public commit count unknown' : 'Contribution count unavailable';
  }
  const label = snapshot.source === 'public_commits'
    ? `${fmtActivityCount(count, 'public commit')}`
    : `${fmtActivityCount(count, 'contribution')}`;
  return snapshot.complete ? label : `${label} (partial results)`;
}

export function activityRangeDescription(
  count: number | null | undefined,
  aligned: Array<number | null>,
  snapshot: GithubSnapshot,
): string {
  const description = activityDescription(count, snapshot);
  if (count === null || count === undefined) return `${description} in the selected dates`;

  const fullCoverage = snapshot.complete && aligned.length > 0 && aligned.every(day => day !== null);
  if (fullCoverage) return `${description} in the selected dates`;

  const hasUnknownDates = aligned.some(day => day === null);
  return `${description} across covered dates${hasUnknownDates ? '; other selected dates are unknown' : ''}`;
}

function fmtActivityCount(count: number, noun: string): string {
  return `${new Intl.NumberFormat().format(count)} ${noun}${count === 1 ? '' : 's'}`;
}

export function alignActivity(daily: InsightsDay[], snapshot: GithubSnapshot | null): Array<number | null> {
  const counts = new Map(snapshot?.daily.map(d => [d.day, d.commits]));
  return daily.map(({ day }) => {
    if (!snapshot || day < snapshot.start_day || day > snapshot.end_day) return null;
    return counts.get(day) ?? null;
  });
}
