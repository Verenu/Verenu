/** Turns the samples of `measure-memory.mjs` into medians, ranges and a table. Pure. */
export const STATES = [
  { id: 'open', label: 'Fresh launch, window open' },
  { id: 'tray', label: 'Window closed to the tray' },
  { id: 'dictated', label: 'After a dictation' },
  { id: 'idle', label: 'Idle after that' },
];
const TIMES = [
  { id: 'windowMs', label: 'Launch to window' },
  { id: 'reopenMs', label: 'Reopen to window' },
];
const DICTATION = [
  { id: 'startMs', label: 'Start to microphone open' },
  { id: 'pillMs', label: 'Start to pill on screen' },
  { id: 'processMs', label: 'Stop to finished text' },
];

export function spread(values) {
  const sorted = values.filter((value) => Number.isFinite(value)).sort((a, b) => a - b);
  if (!sorted.length) return null;
  const middle = sorted.length >> 1;
  const median = sorted.length % 2 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
  return { median, min: sorted[0], max: sorted[sorted.length - 1], n: sorted.length };
}

/** Processes of one kind, so WebKit's helpers add up under one name. */
export function byName(processes) {
  const sums = {};
  for (const { name, bytes } of processes) sums[name] = (sums[name] ?? 0) + bytes;
  return sums;
}

export function summarize({ apps, runs }) {
  return apps.map(({ app }, index) => {
    const own = runs.filter((run) => run.index === index);
    const states = Object.fromEntries(STATES.map(({ id }) => {
      const samples = own.map((run) => run.states[id]).filter(Boolean);
      const names = [...new Set(samples.flatMap((one) => one.processes.map(({ name }) => name)))];
      return [id, samples.length ? {
        total: spread(samples.map((one) => one.bytes)),
        processes: Object.fromEntries(names.map((name) => [name, spread(samples.map((one) => byName(one.processes)[name] ?? 0))])),
      } : null];
    }));
    const times = Object.fromEntries([
      ...TIMES.map(({ id }) => [id, spread(own.map((run) => run.times[id] ?? NaN))]),
      ...DICTATION.map(({ id }) => [id, spread(own.flatMap((run) => run.dictations.map((one) => one[id] ?? NaN)))]),
    ]);
    return { app, runs: own.length, states, times };
  });
}

const MIB = 1024 * 1024;
const cell = (value, unit = 1, digits = 1) => value
  ? `${(value.median / unit).toFixed(digits)} (${(value.min / unit).toFixed(digits)} to ${(value.max / unit).toFixed(digits)})` : '-';

export function table(report) {
  const lines = [`Metric: ${report.metric}`, `Machine: ${report.platform}, ${report.cpu}`, ''];
  const heads = report.summary.map(({ app, runs }, i) => `App ${i + 1}: ${app.split(/[\\/]/).slice(-2).join('/')} (${runs} runs)`);
  lines.push(`| Median (range) | ${heads.join(' | ')} |`, `| --- |${' --- |'.repeat(heads.length)}`);
  for (const { id, label } of STATES) {
    lines.push(`| **${label}, MiB** | ${report.summary.map(({ states }) => cell(states[id]?.total, MIB)).join(' | ')} |`);
    const names = [...new Set(report.summary.flatMap(({ states }) => Object.keys(states[id]?.processes ?? {})))];
    for (const name of names) lines.push(`| ${name} | ${report.summary.map(({ states }) => cell(states[id]?.processes[name], MIB)).join(' | ')} |`);
  }
  for (const { id, label } of [...TIMES, ...DICTATION]) {
    if (report.summary.some(({ times }) => times[id])) lines.push(`| ${label}, ms | ${report.summary.map(({ times }) => cell(times[id], 1, 0)).join(' | ')} |`);
  }
  if (report.failures?.length) lines.push('', `${report.failures.length} failed runs are not included.`);
  return lines.join('\n');
}
