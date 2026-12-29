// Chooses the checks a nightly still needs. The nightly is one commit on top of
// master that only changes the version. Lints and dependency audits do not read the
// version, so one that passed in PR Checks for exactly that master commit is not run
// again. The Mac tests are not either, because Macs are scarce and the same tests run
// on Linux and Windows with the nightly version. All other tests always run: some
// parts of Verenu, and some mistakes in tests, only show in a nightly version.
// If the results cannot be read, everything runs.
import { fileURLToPath } from 'node:url';
import { githubClient, setOutput } from './github.mjs';

// `covers` is the name of the PR Checks job that runs the same check.
export const checks = {
  audits: [{ covers: 'Dependency audits' }],
  linux: [{ covers: 'Linux native regressions' }],
  rust: [
    { row: { os: 'windows-latest', check: 'test' }, covers: null },
    { row: { os: 'windows-latest', check: 'clippy' }, covers: 'Rust lint (windows-latest)' },
    // One Mac does both, which leaves runners free for the installer build.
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

/** Names of the PR Checks jobs that passed for a push of exactly this commit to master. */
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
