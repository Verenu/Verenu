// Reruns a workflow run's failed jobs while the only thing wrong is that GitHub
// never assigned them a runner. GitHub gives up on a queued job after about 15
// minutes, which macOS shortages regularly exceed. Any other failure is left alone.
import { execFile } from 'node:child_process';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';

const MAX_RERUNS = 12;
const POLL_MS = 60_000;
const NOT_ACQUIRED = /^The job was not acquired by Runner of type hosted/;

export function neverGotRunner(job, annotations) {
  return job.conclusion === 'cancelled'
    && !job.runner_name
    && !job.steps?.length
    && annotations.some(({ message }) => NOT_ACQUIRED.test(message));
}

export async function retryUnacquired({ api, runId, attempt, maxReruns = MAX_RERUNS, wait = sleep, log = console.log }) {
  for (let rerun = 0; ; rerun += 1) {
    const unsuccessful = (await api.jobs(runId, attempt))
      .filter(job => job.conclusion !== 'success' && job.conclusion !== 'skipped');
    if (!unsuccessful.length) {
      log(`Attempt ${attempt} has no failed jobs.`);
      return 'passed';
    }
    const real = [];
    for (const job of unsuccessful) {
      if (!neverGotRunner(job, await api.annotations(job.id))) real.push(job);
    }
    if (real.length) {
      log(`Not retrying. These jobs did not fail for lack of a runner: ${real.map(job => job.name).join(', ')}`);
      return 'real-failure';
    }
    const names = unsuccessful.map(job => job.name).join(', ');
    if (rerun === maxReruns) {
      log(`Giving up after ${maxReruns} reruns. Still without a runner: ${names}`);
      return 'exhausted';
    }
    log(`Attempt ${attempt} got no runner for: ${names}. Rerunning the failed jobs.`);
    await api.rerunFailed(runId);
    const previous = attempt;
    for (;;) {
      await wait(POLL_MS);
      let run;
      try {
        run = await api.run(runId);
      } catch (error) {
        log(`Could not read the run, checking again: ${error.message}`);
        continue;
      }
      if (run.run_attempt > previous && run.status === 'completed') {
        attempt = run.run_attempt;
        break;
      }
    }
  }
}

export function githubApi(repository) {
  const exec = promisify(execFile);
  const gh = async (...args) => (await exec('gh', ['api', ...args], { maxBuffer: 64 * 1024 * 1024 })).stdout;
  // One JSON object per line, so paginated pages can be joined safely.
  const list = async (endpoint, filter) => (await gh('--paginate', endpoint, '--jq', filter))
    .split('\n').filter(Boolean).map(line => JSON.parse(line));
  return {
    jobs: (id, attempt) => list(`repos/${repository}/actions/runs/${id}/attempts/${attempt}/jobs?per_page=100`, '.jobs[] | {id, name, conclusion, runner_name, steps}'),
    annotations: id => list(`repos/${repository}/check-runs/${id}/annotations?per_page=100`, '.[] | {message}'),
    run: async id => JSON.parse(await gh(`repos/${repository}/actions/runs/${id}`)),
    rerunFailed: id => gh('--method', 'POST', `repos/${repository}/actions/runs/${id}/rerun-failed-jobs`),
  };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { GITHUB_REPOSITORY, RUN_ID, RUN_ATTEMPT } = process.env;
  const result = await retryUnacquired({ api: githubApi(GITHUB_REPOSITORY), runId: RUN_ID, attempt: Number(RUN_ATTEMPT) });
  if (result === 'exhausted') process.exitCode = 1;
}
