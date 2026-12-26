import { bestScore } from './score.mjs';

export const METRICS = ['meaning', 'invented', 'formatting'];
const mean = (values) => (values.length ? values.reduce((sum, value) => sum + value, 0) / values.length : null);

export function percentile(values, fraction) {
  if (!values.length) return null;
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.ceil(sorted.length * fraction) - 1)];
}

/** One entry per prompt and model, with every case averaged over its repeats. */
export function summarize(cases, results, costOf) {
  const byId = new Map(cases.map((entry) => [entry.id, entry]));
  const groups = new Map();
  for (const result of results) {
    const key = `${result.prompt} | ${result.model}`;
    if (!groups.has(key)) groups.set(key, { key, prompt: result.prompt, model: result.model, runs: [] });
    const entry = byId.get(result.case);
    const scored = result.output === null ? null
      : bestScore({ expected: entry.expected, accepted: entry.accepted, terms: entry.terms, output: result.output, spoken: [entry.spoken, entry.alternate ?? ''] });
    groups.get(key).runs.push({ ...result, score: scored, cost: result.output === null ? null : costOf(result) });
  }
  return [...groups.values()].map((group) => {
    const answered = group.runs.filter((run) => run.score);
    const perCase = cases.map((entry) => {
      const runs = answered.filter((run) => run.case === entry.id);
      const values = Object.fromEntries(METRICS.map((metric) => [metric, mean(runs.map((run) => run.score[metric]))]));
      const attempted = group.runs.filter((run) => run.case === entry.id).length;
      const passes = runs.filter((run) => run.score.pass).length;
      return { id: entry.id, categories: entry.categories, runs, answered: runs.length, ...values, passes, // No answer is a failure too. Quality is only measured on answers.
        attempted, pass_rate: attempted ? passes / attempted : null };
    });
    const usable = perCase.filter((entry) => entry.answered);
    const priced = answered.filter((run) => run.cost !== null);
    return {
      ...group,
      per_case: perCase,
      totals: {
        ...Object.fromEntries(METRICS.map((metric) => [metric, mean(usable.map((entry) => entry[metric]))])),
        pass_rate: mean(perCase.filter((entry) => entry.attempted).map((entry) => entry.pass_rate)),
        // Repeats of one case that disagree about passing.
        unstable: usable.filter((entry) => entry.passes > 0 && entry.passes < entry.attempted).length,
        rejected: answered.filter((run) => run.guard).length,
        errors: group.runs.length - answered.length,
        unanswered_cases: perCase.length - usable.length,
        p50_ms: percentile(answered.map((run) => run.latency_ms), 0.5),
        p95_ms: percentile(answered.map((run) => run.latency_ms), 0.95),
        cost_per_1000: priced.length === answered.length && priced.length ? mean(priced.map((run) => run.cost)) * 1000 : null,
      },
    };
  });
}

function random(seed) {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** 95% interval for the average change per case, by resampling cases. */
function interval(deltas) {
  if (deltas.length < 2) return null;
  const next = random(1);
  const means = Array.from({ length: 2000 }, () => mean(deltas.map(() => deltas[Math.floor(next() * deltas.length)]))).sort((a, b) => a - b);
  return [means[50], means[1949]];
}

/** Compares two groups on the cases both tried, and quality on those both answered. Regressions are always listed. */
export function compare(before, after) {
  const pairs = before.per_case.map((old, index) => [old, after.per_case[index]]).filter(([old, now]) => old.attempted && now.attempted);
  const both = pairs.filter(([old, now]) => old.answered && now.answered);
  const change = (metric) => {
    const used = metric === 'pass_rate' ? pairs : both;
    const deltas = used.map(([old, now]) => now[metric] - old[metric]);
    return { before: mean(used.map(([old]) => old[metric])), after: mean(used.map(([, now]) => now[metric])), interval: interval(deltas) };
  };
  const moved = (direction) => pairs
    .map(([old, now]) => ({ id: old.id, categories: old.categories, pass_rate: [old.pass_rate, now.pass_rate], ...Object.fromEntries(METRICS.map((metric) => [metric, [old[metric], now[metric]]])) }))
    .filter((entry) => ['pass_rate', ...METRICS].some((metric) => {
      const [old, now] = entry[metric];
      // A case that stopped being answered got worse, and one that started got better.
      if (old === null || now === null) return old !== now && direction === (now === null ? -1 : 1);
      return direction * (now - old) > (metric === 'pass_rate' ? 0 : 0.05);
    }));
  const worse = moved(-1);
  // A case that moved both ways counts as worse, so a regression is never softened.
  const better = moved(1).filter((entry) => !worse.some((other) => other.id === entry.id));
  return {
    before: before.key, after: after.key, cases: pairs.length, answered: both.length,
    metrics: Object.fromEntries([...METRICS, 'pass_rate'].map((metric) => [metric, change(metric)])),
    worse, better,
  };
}

const percent = (value) => (value === null ? '-' : `${(value * 100).toFixed(1)}%`);
const points = ([low, high]) => `${low >= 0 ? '+' : ''}${(low * 100).toFixed(1)} to ${high >= 0 ? '+' : ''}${(high * 100).toFixed(1)}`;

function table(header, rows) {
  return [header, header.map(() => '---'), ...rows].map((row) => `| ${row.join(' | ')} |`).join('\n');
}

export function scoreTable(groups) {
  return table(
    ['Prompt', 'Model', 'Pass', 'Meaning kept', 'Nothing invented', 'Formatting', 'Unstable cases', 'Blocked by guard', 'Errors', 'p50', 'p95', 'Cost / 1,000'],
    groups.map(({ prompt, model, totals }) => [
      prompt, model, ...['pass_rate', ...METRICS].map((metric) => percent(totals[metric])),
      totals.unstable, totals.rejected, totals.errors,
      totals.p50_ms === null ? '-' : `${totals.p50_ms} ms`, totals.p95_ms === null ? '-' : `${totals.p95_ms} ms`,
      totals.cost_per_1000 === null ? 'unknown' : `$${totals.cost_per_1000.toFixed(3)}`,
    ]),
  );
}

export function comparisonText(result) {
  const label = { pass_rate: 'Pass', meaning: 'Meaning kept', invented: 'Nothing invented', formatting: 'Formatting' };
  const list = (entries) => (entries.length
    ? table(['Case', 'Type', ...Object.values(label)], entries.map((entry) => [entry.id, entry.categories.join(', '), ...Object.keys(label).map((metric) => `${percent(entry[metric][0])} to ${percent(entry[metric][1])}`)]))
    : 'None.');
  return [
    `### ${result.before} compared with ${result.after}`, '',
    `${result.cases} cases tried by both, ${result.answered} answered by both. A missing answer counts as a failed case and shows as "-". A change whose range includes zero may be chance.`, '',
    table(['Score', 'Before', 'After', '95% range of the change, in points'], Object.entries(result.metrics).map(([metric, value]) => [label[metric], percent(value.before), percent(value.after), value.interval ? points(value.interval) : 'too few cases'])), '',
    `**Got worse (${result.worse.length})**`, '', list(result.worse), '', `**Got better (${result.better.length})**`, '', list(result.better), '',
  ].join('\n');
}

const quote = (text) => text.split('\n').map((line) => `> ${line}`).join('\n');

/** Every answer with the words behind its score, for checking the scoring by hand. */
export function answersText(cases, groups) {
  return cases.map((entry) => [
    `### ${entry.id}`, '', `Type: ${entry.categories.join(', ') || 'none'}. Cleanup ${entry.intensity}, tone ${entry.profile}.${entry.partial ? ' Imported from history, so vocabulary and saved instructions are missing.' : ''}`, '',
    'Spoken:', '', quote(entry.spoken), '', 'Expected:', '', quote(entry.expected), '',
    ...groups.flatMap((group) => group.runs.filter((run) => run.case === entry.id).sort((a, b) => a.run - b.run).flatMap((run) => {
      const title = `**${group.key}, run ${run.run}:** `;
      if (!run.score) return [`${title}error: ${run.error}`, ''];
      const why = Object.entries(run.score.why).filter(([, values]) => values.length).map(([name, values]) => `- ${name.replace('_', ' ')}: ${values.join('; ')}`);
      return [`${title}${run.score.pass ? 'pass' : 'fail'}, meaning ${percent(run.score.meaning)}, nothing invented ${percent(run.score.invented)}, formatting ${percent(run.score.formatting)}${run.guard ? ', the app would reject this and retry' : ''}`, '', quote(run.output), '', ...why, ''];
    })),
  ].join('\n')).join('\n');
}
