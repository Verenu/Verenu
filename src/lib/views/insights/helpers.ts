const subCentUsd = new Intl.NumberFormat('en-US', {
  style: 'currency',
  currency: 'USD',
  minimumSignificantDigits: 2,
  maximumSignificantDigits: 4,
  useGrouping: false,
});

export function fmtNumber(n: number): string {
  return Math.round(n).toLocaleString();
}

export function fmtCompact(n: number): { value: string; suffix: string } {
  const abs = Math.abs(n);
  if (Math.round(abs / 1000) >= 1000) return { value: (n / 1e6).toFixed(1), suffix: 'M' };
  if (Math.round(abs) >= 1000) return { value: (n / 1000).toFixed(1), suffix: 'k' };
  return { value: String(Math.round(n)), suffix: '' };
}

export function fmtUsd(n: number | null): string {
  if (n === null) return '—';
  if (n === 0) return '$0.00';
  if (n > 0 && n < 0.01) {
    return subCentUsd.format(n);
  }
  if (n < 0) {
    const abs = n.toFixed(2).replace('-', '');
    return abs === '0.00' ? '$0.00' : `-$${abs}`;
  }
  return `$${n.toFixed(2)}`;
}

export function fmtDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) return '0s';
  const totalSeconds = Math.round(ms / 1000);
  const h = Math.floor(totalSeconds / 3600);
  const m = Math.floor((totalSeconds % 3600) / 60);
  const s = totalSeconds % 60;
  if (h > 0) return `${h}h ${m}m`;
  if (m > 0) return `${m}m ${String(s).padStart(2, '0')}s`;
  return `${s}s`;
}

export function pctDelta(current: number, previous: number): number | null {
  if (!Number.isFinite(current) || !Number.isFinite(previous) || previous <= 0) return null;
  return ((current - previous) / previous) * 100;
}

/** The next round axis top. Every step halves to a round middle tick. */
export function niceCeiling(max: number): number {
  if (!Number.isFinite(max) || max <= 0) return 1;
  const magnitude = 10 ** Math.floor(Math.log10(max));
  const step = [1, 2, 3, 4, 5, 6, 8].find((size) => max / magnitude <= size + 1e-9) ?? 10;
  return step * magnitude;
}

export function parseLocalDay(day: string): Date {
  const [y, m, d] = day.split('-').map(Number);
  if (!Number.isInteger(y) || !Number.isInteger(m) || !Number.isInteger(d) || y < 1) {
    return new Date(NaN);
  }
  const date = new Date(y, m - 1, d);
  return date.getFullYear() === y && date.getMonth() === m - 1 && date.getDate() === d
    ? date
    : new Date(NaN);
}

export function fmtDay(day: string): string {
  try {
    const date = parseLocalDay(day);
    if (Number.isNaN(date.getTime())) return day;
    return date.toLocaleDateString([], { month: 'short', day: 'numeric' });
  } catch {
    return day;
  }
}

export function fmtDayLong(day: string): string {
  try {
    const date = parseLocalDay(day);
    if (Number.isNaN(date.getTime())) return day;
    return date.toLocaleDateString([], {
      weekday: 'short',
      month: 'short',
      day: 'numeric',
    });
  } catch {
    return day;
  }
}

export function fmtHour(hour: number): string {
  const suffix = hour < 12 ? 'AM' : 'PM';
  const h = hour % 12 === 0 ? 12 : hour % 12;
  return `${h} ${suffix}`;
}
