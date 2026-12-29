import { describe, expect, it, vi } from 'vitest';
import {
  filterLogs,
  formatBytes,
  formatDuration,
  frontendIpcActivity,
  p95,
  processRows,
  pushBounded,
  runtimeModelLabel,
  spanWidth,
  type ResourceSnapshot,
} from './diagnostics';

const log = (level: string, message: string, subsystem = 'pipeline') => ({
  timestamp_ms: Date.parse('2026-09-09T00:00:00.000Z'),
  level,
  subsystem,
  operation: null,
  stage: null,
  message,
  trace_id: 'tr-a',
  session_id: null,
  duration_ms: null,
  outcome: null,
});

describe('diagnostics helpers', () => {
  it('keeps bounded history newest-first at the limit', () => {
    expect(pushBounded([1, 2, 3], 4, 3)).toEqual([2, 3, 4]);
  });

  it('filters logs by level, subsystem, query, and trace', () => {
    const logs = [log('info', 'audio accepted'), log('error', 'provider timeout', 'api')];
    expect(filterLogs(logs, 'timeout', 'all', 'all', '')).toHaveLength(1);
    expect(filterLogs(logs, '', 'error', 'api', 'tr-a')).toHaveLength(1);
    expect(filterLogs(logs, '', 'warn', 'all', '')).toHaveLength(0);
  });

  it('calculates a bounded percentile and timeline widths', () => {
    expect(p95([3, 1, 2, 10])).toBe(10);
    expect(spanWidth(25, 100)).toBe(25);
    expect(spanWidth(null, 100)).toBe(0);
  });

  it('formats unavailable and machine values without fake zeroes', () => {
    expect(formatDuration(null)).toBe('Unavailable');
    expect(formatBytes(null)).toBe('Unavailable');
    expect(formatBytes(1024 * 1024)).toBe('1.00 MiB');
    expect(formatDuration(1_250)).toBe('1.25 s');
  });

  it('labels local model runtime as Off instead of a missing-data error', () => {
    expect(runtimeModelLabel(null)).toBe('Off');
    expect(runtimeModelLabel({ is_loaded: false, current_model_id: null })).toBe('Off');
    expect(runtimeModelLabel({ is_loading: true, current_model_id: null })).toBe('Loading');
    expect(runtimeModelLabel({ is_downloading: true, downloading_model_id: 'small' })).toBe(
      'Downloading small',
    );
    expect(runtimeModelLabel({ current_model_id: 'whisper-large' })).toBe('whisper-large');
  });

  it('keeps frontend IPC metrics metadata-only and bounded', () => {
    const started = frontendIpcActivity.start('diagnostics-test');
    frontendIpcActivity.finish('diagnostics-test', started, false);
    const metric = frontendIpcActivity.snapshot().find((item) => item.command === 'diagnostics-test');
    expect(metric?.calls).toBe(1);
    expect(metric?.failures).toBe(1);
    expect(metric?.samples.length).toBeLessThanOrEqual(64);
  });

  it('reports the current percentile without letting callers mutate retained samples', () => {
    const now = vi.spyOn(Date, 'now').mockReturnValue(1000);
    try {
      for (let duration = 1; duration <= 70; duration++) {
        frontendIpcActivity.start('percentile-test');
        frontendIpcActivity.finish('percentile-test', 1000 - duration, true);
      }
      const snapshot = () => frontendIpcActivity.snapshot().find((item) => item.command === 'percentile-test')!;
      const metric = snapshot();
      expect(metric.samples).toHaveLength(64);
      expect(metric.p95_duration_ms).toBe(67);
      metric.samples.fill(0);
      expect(snapshot().p95_duration_ms).toBe(67);
      frontendIpcActivity.start('percentile-test');
      frontendIpcActivity.finish('percentile-test', 800, true);
      expect(snapshot().p95_duration_ms).toBe(68);
    } finally { now.mockRestore(); }
  });
});

describe('process rows', () => {
  const MiB = 1024 * 1024;
  const snapshot = (over: Partial<ResourceSnapshot>): ResourceSnapshot => ({ observed_at_ms: 0, child_processes: [], ...over });

  it('lists Verenu itself, so the rows add up to the total', () => {
    const rows = processRows(snapshot({
      resident_bytes: 448 * MiB,
      main_process: { label: 'verenu', pid: 1, resident_bytes: 165 * MiB },
      child_processes: [{ label: 'network', pid: 3, resident_bytes: 9 * MiB }, { label: 'web', pid: 2, resident_bytes: 274 * MiB }],
    }));
    expect(rows.map(({ label }) => label)).toEqual(['web', 'Verenu (main process)', 'network']);
    expect(rows.reduce((sum, { bytes }) => sum + (bytes ?? 0), 0)).toBe(448 * MiB);
  });

  it('names what a cut-off list leaves out', () => {
    const rows = processRows(snapshot({ resident_bytes: 100 * MiB, main_process: { label: 'verenu', resident_bytes: 60 * MiB } }));
    expect(rows[rows.length - 1]).toMatchObject({ label: 'Other processes', bytes: 40 * MiB });
  });

  it('copes with a snapshot from before the main process was listed', () => {
    expect(processRows(null)).toEqual([]);
    expect(processRows(snapshot({ resident_bytes: 100 * MiB }))).toEqual([]);
  });
});
