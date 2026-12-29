// GitHub starts scheduled workflows hours late, so the nightly is scheduled several
// times a morning. This decides whether a scheduled start still has work to do.
import { fileURLToPath } from 'node:url';
import { githubClient, setOutput } from './github.mjs';

const HOUR = 3_600_000;
const NIGHTLY_TAG = /^Verenu-\d+\.\d+\.\d+-nightly\.\d{8}(\.\d+)?$/;
// Long enough to cover a whole morning of starts, short enough that a late nightly does not cost the next day's.
const WINDOW = 12 * HOUR;
// nightly-follow-up.mjs needs a moment to rerun a failed nightly.
const SETTLE = HOUR / 4;

export function nightlyDue({ event, now, releases, runs, runId, masterSha }) {
  if (event !== 'schedule') return { due: true, reason: `started by ${event}` };
  const recent = time => now - Date.parse(time) < WINDOW;
  const published = releases.find(release => !release.draft && NIGHTLY_TAG.test(release.tag_name) && recent(release.published_at));
  if (published) return { due: false, reason: `${published.tag_name} was published at ${published.published_at}` };
  const others = runs.filter(run => run.id !== runId && recent(run.updated_at));
  const active = others.find(run => run.status !== 'completed' && run.id < runId);
  if (active) return { due: false, reason: `run ${active.id} is still going` };
  const failed = others.find(run => run.conclusion === 'failure' && (run.head_sha === masterSha || now - Date.parse(run.updated_at) < SETTLE));
  if (failed) return { due: false, reason: `run ${failed.id} already failed on ${failed.head_sha.slice(0, 8)}, and its own retries cover it` };
  return { due: true, reason: 'no nightly was published in the last 12 hours' };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { GITHUB_EVENT_NAME, GITHUB_RUN_ID, MASTER_SHA } = process.env;
  const github = githubClient();
  const scheduled = GITHUB_EVENT_NAME === 'schedule';
  const { due, reason } = nightlyDue({
    event: GITHUB_EVENT_NAME,
    now: Date.now(),
    runId: Number(GITHUB_RUN_ID),
    masterSha: MASTER_SHA,
    releases: scheduled ? await github.json('releases?per_page=50') : [],
    runs: scheduled ? (await github.json('actions/workflows/morning-release.yml/runs?per_page=30')).workflow_runs : [],
  });
  console.log(`${due ? 'Building' : 'Nothing to do'}: ${reason}.`);
  setOutput('due', due);
}
