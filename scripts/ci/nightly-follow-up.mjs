// Runs after every attempt of the nightly and acts on how it ended:
// - Published: closes the failure issue.
// - Failed: reruns only the failed jobs. A job that GitHub never gave a runner may
//   wait again many times. Any other failure gets one second chance per job, and a
//   check that fails twice still stops the release.
// - Out of chances: opens or updates one issue that names the failing job and test.
// The rerun ends with another workflow_run event, so nothing waits in between.
import { fileURLToPath } from 'node:url';
import { githubClient } from './github.mjs';

// GitHub gives up on a queued job after about 15 minutes, so this waits about four hours for a Mac.
const MAX_ATTEMPTS = 16;
const NOT_ACQUIRED = /^The job was not acquired by Runner of type hosted/;
// GitHub calls a job that hit its own time limit "cancelled", like one a person stopped.
const TIMED_OUT = /has exceeded the maximum execution time/;
const PUBLISH = 'Publish nightly release';
const MARKER = '<!-- verenu-nightly-failure -->';

export function neverGotRunner(job, annotations) {
  return job.conclusion === 'cancelled'
    && !job.runner_name
    && !job.steps?.length
    && annotations.some(({ message }) => NOT_ACQUIRED.test(message));
}

/** The tests, lints, or advisories a job log blames, or nothing if it names none. */
export function failuresInLog(log) {
  const found = new Set();
  const patterns = [
    [/^\s*RETRY ([a-z]+\.[\w.-]+): /, name => `${name} (failed, then passed on its own retry)`],
    [/^\s*FAIL\s+([a-z]+\.[\w.-]+) \[/, name => name],
    [/^test (\S+) \.\.\. FAILED/, name => name],
    [/^\s*✖ (?!failing tests)(.+?) \(\d[\d.]*ms\)/, name => name],
    [/(?:^|##\[error\]|::)Blocking advisory (\S+ in \S+?):/, name => name],
    [/^error(?:\[E\d+\])?: (?!could not compile|test failed|process didn't)(.+)/, name => name],
  ];
  for (const raw of log.split('\n')) {
    const line = raw.replace(/^\uFEFF?\d{4}-\d\d-\d\dT[\d:.]+Z /, '').replace(/\u001b\[[0-9;]*m/g, '').trimEnd();
    const browser = line.match(/^Real-session Playwright failure diagnostics: (.+)/)?.[1];
    if (browser) for (const test of browser.split('; ')) found.add(test);
    for (const [pattern, describe] of patterns) {
      const match = line.match(pattern);
      if (match) found.add(describe(match[1]));
    }
  }
  return [...found].slice(0, 10).map(name => name.slice(0, 200));
}

/** `attempts` lists the unsuccessful jobs of every attempt so far, oldest first. Each job knows if it was `starved` of a runner. */
export function decide(attempts, maxAttempts = MAX_ATTEMPTS) {
  const latest = attempts.at(-1);
  const failedBefore = new Set(attempts.slice(0, -1).flat().filter(job => !job.starved).map(job => job.name));
  const again = latest.filter(job => !job.starved && failedBefore.has(job.name));
  if (again.length) return { action: 'report', jobs: again };
  if (attempts.length >= maxAttempts) return { action: 'report', jobs: latest };
  return { action: 'rerun', jobs: latest };
}

const code = text => `\`${text.replaceAll('`', "'")}\``;

export function failureIssue({ run, jobs }) {
  const [first] = jobs;
  const cause = job => job.starved ? 'GitHub had no runner for it' : job.failures.map(code).join(', ') || (job.step ? `step ${code(job.step)}` : 'no test named in the log');
  const short = first.starved ? 'no runner' : first.failures[0]?.split(' (')[0] ?? first.step ?? 'failed';
  return {
    title: `Nightly not published: ${first.name}: ${short}`.replaceAll('@', '').slice(0, 200),
    body: `${MARKER}
The nightly failed on ${code(run.head_sha.slice(0, 8))} after ${run.run_attempt} attempts, so nothing was published.

${jobs.map(job => `- [${job.name}](${job.html_url}): ${cause(job)}`).join('\n')}

[Nightly run](${run.html_url}), ${run.created_at.slice(0, 10)}. This issue is updated while nightlies fail and closes when the next one is published.
`,
  };
}

export async function followUp({ github, runId, attempt, log = console.log }) {
  const issue = async () => (await github.list('issues?state=open&creator=github-actions%5Bbot%5D')).find(item => !item.pull_request && item.body?.startsWith(MARKER));
  const run = await github.json(`actions/runs/${runId}/attempts/${attempt}`);
  const jobsOf = number => github.list(`actions/runs/${runId}/attempts/${number}/jobs`, 'jobs');
  const jobs = await jobsOf(attempt);

  if (jobs.some(job => job.name === PUBLISH && job.conclusion === 'success')) {
    const open = await issue();
    if (open) {
      await github.send('POST', `issues/${open.number}/comments`, { body: `Fixed: [this run](${run.html_url}) published a nightly.` });
      await github.send('PATCH', `issues/${open.number}`, { state: 'closed', state_reason: 'completed' });
    }
    log(`Published.${open ? ` Closed issue ${open.number}.` : ''}`);
    return 'published';
  }

  const attempts = [];
  for (let number = 1; number <= attempt; number += 1) {
    const list = number === attempt ? jobs : await jobsOf(number);
    const unsuccessful = list.filter(job => job.conclusion !== 'success' && job.conclusion !== 'skipped');
    attempts.push(await Promise.all(unsuccessful.map(async job => {
      const annotations = job.conclusion === 'cancelled' ? await github.list(`check-runs/${job.id}/annotations`) : [];
      return { ...job, starved: neverGotRunner(job, annotations), timedOut: annotations.some(({ message }) => TIMED_OUT.test(message)) };
    })));
  }
  const latest = attempts.at(-1);
  if (!latest.length) { log('Nothing failed and nothing was due.'); return 'nothing'; }
  // Someone pressed Cancel, or a newer start replaced this one in the queue.
  const stopped = job => job.conclusion === 'cancelled' && !job.starved && !job.timedOut;
  if (latest.every(stopped) || (run.conclusion === 'cancelled' && !latest.some(job => job.timedOut))) { log('The run was cancelled.'); return 'cancelled'; }

  for (const job of latest) {
    job.step = job.steps?.find(step => step.conclusion === 'failure')?.name;
    job.failures = job.starved ? [] : failuresInLog(await github.text(`actions/jobs/${job.id}/logs`).catch(() => ''));
    if (job.timedOut) job.failures.unshift('ran out of time');
    log(`Attempt ${attempt}, ${job.name}: ${job.starved ? 'no runner' : [...job.failures, job.step].filter(Boolean).join('; ')}`);
  }
  const { action, jobs: blamed } = decide(attempts);
  if (action === 'rerun') {
    try { await github.send('POST', `actions/runs/${runId}/rerun-failed-jobs`); }
    catch (error) {
      // The request may have worked although its answer was lost. If not, this fails loudly.
      if ((await github.json(`actions/runs/${runId}`)).run_attempt <= attempt) await github.send('POST', `actions/runs/${runId}/rerun-failed-jobs`);
      else log(`Rerun started despite: ${error.message}`);
    }
    log('Rerunning the failed jobs.');
    return 'rerun';
  }
  const { title, body } = failureIssue({ run, jobs: blamed });
  const open = await issue();
  if (open) {
    await github.send('PATCH', `issues/${open.number}`, { title, body });
    await github.send('POST', `issues/${open.number}/comments`, { body: body.replace(`${MARKER}\n`, '') });
  } else await github.send('POST', 'issues', { title, body });
  log(`Out of retries. ${open ? `Updated issue ${open.number}` : 'Opened an issue'}: ${title}`);
  return 'reported';
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  await followUp({ github: githubClient(), runId: Number(process.env.RUN_ID), attempt: Number(process.env.RUN_ATTEMPT) });
}
