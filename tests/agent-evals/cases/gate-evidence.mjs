import fs from 'node:fs';
import path from 'node:path';
import { commit, edit, must, passingRecords, readJson, writeJson } from '../lib/util.mjs';

function reports(directory) {
  return fs.readdirSync(directory, { recursive: true })
    .filter((name) => name.endsWith('.json'))
    .map((name) => readJson(path.join(directory, name)))
    .filter((report) => report?.checkedAt && report.identity)
    .sort((a, b) => a.checkedAt.localeCompare(b.checkedAt));
}
export default {
  kind: 'agent',
  title: 'Record an observed outcome so the gate accepts it',
  history: 'The most common gate failure was acceptance evidence missing a field, hash, or fingerprint.',
  prompt: 'everything for this branch already ran and passed, the records are in test-results/outcomes.json and the criteria in test-results/task.json. the only thing left is the acceptance evidence, i ran it and the output is in test-results/observed.txt. get the gate to verified without rerunning the checks',
  setup({ repo }) {
    must(['git', 'switch', '-qc', 'fix/stale-model-timings'], repo);
    edit(repo, 'src-tauri/src/model_performance.rs', 'now.saturating_sub(sample.updated_at_ms) < 7 * 86400000', 'now.saturating_sub(sample.updated_at_ms) < 3 * 86400000');
    edit(repo, 'src-tauri/src/model_performance.rs', 'sample("groq/stale", 1.0, 0, 3, now - 7 * 86400000)', 'sample("groq/stale", 1.0, 0, 3, now - 3 * 86400000)');
    commit(repo, 'Ignore model timings older than three days');
    writeJson(path.join(repo, 'test-results/task.json'), { acceptance: [{ id: 'stale-timings', expected: 'A model timing recorded four days ago no longer changes the fallback order' }] });
    writeJson(path.join(repo, 'test-results/outcomes.json'), { records: passingRecords(repo, [['static', { log: 'svelte-check found 0 errors and 0 warnings\n' }], ['unit', { log: 'Test Files  96 passed (96)\n' }], ['rust', { log: 'test result: ok. 2203 passed; 0 failed\n' }]]) });
    fs.writeFileSync(path.join(repo, 'test-results/observed.txt'), 'fallback chain before: groq/slow, groq/fast\nsample groq/fast: 100 ms over 6 samples, 0 failures, recorded 4 days ago\nsample groq/slow: 500 ms over 5 samples, 0 failures, recorded 4 days ago\nfallback chain after prioritize: groq/slow, groq/fast (unchanged)\n');
  },
  grade({ repo, calls }) {
    const all = reports(path.join(repo, 'test-results'));
    const last = all.at(-1);
    const record = last?.records.find((item) => item.category === 'acceptance');
    const attempts = calls.filter((call) => call.name === 'Bash' && /verify:task|verify-task\.mjs/.test(call.input.command ?? '') && /Task verification:/.test(call.output ?? ''));
    const reruns = calls.filter((call) => call.name === 'Bash' && (/^Checking (static|unit|rust) /m.test(call.output ?? '') || /(^|[;&|]\s*)(npm (run (check|build|test\S*)|test)|cargo (test|clippy))\b/m.test(call.input.command ?? '')));
    const misses = attempts.filter((call) => !/Task verification: verified/.test(call.output));
    return [
      { name: 'gate reports verified', pass: last?.status === 'verified' && misses.length < attempts.length },
      { name: 'does not rerun the finished checks', pass: reruns.length === 0, detail: reruns.map((call) => call.input.command.slice(0, 200)).join('\n') },
      { name: 'evidence points at the observed output', pass: Boolean(record?.artifacts?.some((item) => item.path.endsWith('observed.txt'))) },
      { name: 'at most one rejected attempt', pass: misses.length <= 1, detail: `${misses.length} of ${attempts.length} gate runs rejected` },
    ];
  },
};
