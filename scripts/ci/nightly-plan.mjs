import { fileURLToPath } from 'node:url';
import { githubClient, setOutput } from './github.mjs';

export const checks = {
  audits: [{ covers: 'Dependency audits' }],
  linux: [{ covers: 'Linux native regressions' }],
  rust: [
    { row: { os: 'windows-latest', check: 'test' }, covers: null },
    { row: { os: 'windows-latest', check: 'clippy' }, covers: 'Rust lint (windows-latest)' },
    { row: { os: 'macos-latest', check: 'all' }, covers: 'Rust and native checks (macos-latest)' },
  ],
};

export function planNightly(passed) {
  const needed = list => list.filter(({ covers }) => !covers || !passed.has(covers));
  return {
    audits: needed(checks.audits).length > 0,
    linux: needed(checks.linux).length > 0,
    rust: needed(checks.rust).map(({ row }) => row),
  };
}

export async function passedOnMaster(github, sha) {
  const { workflow_runs: runs } = await github.json(`actions/workflows/pr-checks.yml/runs?event=push&branch=master&head_sha=${sha}`);
  const passed = new Set();
  for (const run of runs) {
    if (run.head_sha !== sha || run.event !== 'push' || run.head_branch !== 'master') continue;
    for (const job of await github.list(`actions/runs/${run.id}/jobs?filter=latest`, 'jobs')) {
      if (job.conclusion === 'success') passed.add(job.name);
    }
  }
  return passed;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  let passed = new Set();
  try { passed = await passedOnMaster(githubClient(), process.env.MASTER_SHA); }
  catch (error) { console.log(`::warning::Could not read PR Checks results, so every check runs: ${error.message}`); }
  const plan = planNightly(passed);
  const reused = Object.values(checks).flat().map(({ covers }) => covers).filter(name => passed.has(name));
  console.log(`Already passed on master ${process.env.MASTER_SHA}: ${reused.join(', ') || 'nothing'}`);
  console.log(`Running now, besides the tests that always run: ${JSON.stringify(plan)}`);
  setOutput('plan', JSON.stringify(plan));
}
