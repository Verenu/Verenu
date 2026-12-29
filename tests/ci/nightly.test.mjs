import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import YAML from 'yaml';
import { root } from '../../scripts/verification/identity.mjs';
import { githubClient } from '../../scripts/ci/github.mjs';
import { compareAdvisories, npmAdvisories, rustAdvisories } from '../../scripts/ci/nightly-audit.mjs';
import { decide, failuresInLog, followUp, neverGotRunner } from '../../scripts/ci/nightly-follow-up.mjs';
import { nightlyDue } from '../../scripts/ci/nightly-gate.mjs';
import { checks, passedOnMaster, planNightly } from '../../scripts/ci/nightly-plan.mjs';
import { matrices } from '../../scripts/ci/pr-plan.mjs';

const workflow = name => YAML.parse(fs.readFileSync(path.join(root, '.github/workflows', name), 'utf8'));
const notAcquired = [{ message: 'The job was not acquired by Runner of type hosted even after multiple attempts' }];
const waiting = { id: 1, name: 'Build macos installers', conclusion: 'cancelled', runner_name: '', steps: [] };
const broken = { id: 2, name: 'UI tests', conclusion: 'failure', runner_name: 'GitHub Actions 2', steps: [{ name: 'Run suites', conclusion: 'failure' }] };
const outOfTime = [{ message: 'The job has exceeded the maximum execution time of 1m0s' }, { message: 'The operation was canceled.' }];
const slow = { ...broken, id: 6, conclusion: 'cancelled' };
const passed = { id: 3, name: 'Build linux installers', conclusion: 'success', runner_name: 'GitHub Actions 1', steps: [{}] };
const unpublished = { id: 4, name: 'Publish nightly release', conclusion: 'skipped', runner_name: '', steps: [] };
const published = { ...unpublished, conclusion: 'success' };
const marker = '<!-- verenu-nightly-failure -->';

/** Follows a nightly whose attempts end with these jobs. Returns what it did and wrote. */
async function follow(attempts, { issues = [], conclusion = 'failure', rerunError } = {}) {
  const writes = [];
  let reruns = 0;
  const github = {
    json: async path => ({ run_attempt: attempts.length + (path.includes('/attempts/') ? 0 : reruns), conclusion, head_sha: 'cad88fd005f0', html_url: 'https://run', created_at: '2026-12-28T23:59:40Z' }),
    list: async path => {
      if (path.startsWith('issues')) return issues;
      if (path.startsWith('check-runs/')) return { [waiting.id]: notAcquired, [slow.id]: outOfTime }[path.split('/')[1]] ?? [];
      return attempts[Number(path.match(/attempts\/(\d+)/)[1]) - 1].map(job => ({ ...job }));
    },
    text: async () => '2026-12-29T00:05:00.1Z   FAIL  ui.dictionary [6.12s]\n',
    send: async (method, path, body) => {
      if (path.endsWith('rerun-failed-jobs')) {
        reruns += 1;
        if (rerunError) throw new Error('HTTP 502');
      }
      writes.push([method, path, body]);
    },
  };
  return { result: await followUp({ github, runId: 9, attempt: attempts.length, log: () => {} }), writes };
}

test('only a job GitHub never assigned counts as missing a runner', () => {
  assert.equal(neverGotRunner(waiting, notAcquired), true);
  assert.equal(neverGotRunner(waiting, [{ message: 'The run was canceled by @someone.' }]), false);
  assert.equal(neverGotRunner({ ...waiting, runner_name: 'GitHub Actions 3', steps: [{}] }, notAcquired), false);
  assert.equal(neverGotRunner(broken, []), false);
});

test('a job may wait for a runner many times, but fails for real only twice', () => {
  const starved = { ...waiting, starved: true };
  assert.equal(decide(Array(15).fill([starved])).action, 'rerun');
  assert.equal(decide(Array(16).fill([starved])).action, 'report');
  assert.equal(decide([[broken, starved]]).action, 'rerun');
  assert.equal(decide([[broken], [starved]]).action, 'rerun');
  // Another job's first failure still gets its own second chance.
  assert.equal(decide([[broken], [{ ...broken, name: 'Publish' }]]).action, 'rerun');
  assert.deepEqual(decide([[broken], [starved], [broken, starved]]), { action: 'report', jobs: [broken] });
});

test('a failed nightly reruns only its failed jobs', async () => {
  for (const jobs of [[waiting, passed, unpublished], [broken, passed, unpublished], [waiting, broken, unpublished]]) {
    assert.deepEqual(await follow([jobs]), { result: 'rerun', writes: [['POST', 'actions/runs/9/rerun-failed-jobs', undefined]] });
  }
  // The answer to a rerun got lost, but GitHub started it.
  assert.deepEqual(await follow([[waiting]], { rerunError: true }), { result: 'rerun', writes: [] });
});

test('a nightly that fails twice opens one issue that names the job and test, and later ones update it', async () => {
  const attempts = [[broken, unpublished], [broken, unpublished]];
  const opened = await follow(attempts);
  assert.equal(opened.result, 'reported');
  const [[method, target, { title, body }], ...rest] = opened.writes;
  assert.deepEqual([method, target, rest], ['POST', 'issues', []]);
  assert.equal(title, 'Nightly not published: UI tests: ui.dictionary');
  assert.ok(body.startsWith(marker));
  assert.match(body, /`ui\.dictionary`/);
  assert.match(body, /cad88fd0/);
  const other = { number: 6, body: 'Unrelated' };
  const updated = await follow(attempts, { issues: [other, { number: 7, body: `${marker}\nolder` }] });
  assert.deepEqual(updated.writes.map(([verb, place]) => [verb, place]), [['PATCH', 'issues/7'], ['POST', 'issues/7/comments']]);
});

test('the issue closes when a nightly is published, and not when nothing was due', async () => {
  const issues = [{ number: 7, body: marker }];
  const done = await follow([[broken, unpublished], [passed, published]], { issues, conclusion: 'success' });
  assert.equal(done.result, 'published');
  assert.deepEqual(done.writes.at(-1), ['PATCH', 'issues/7', { state: 'closed', state_reason: 'completed' }]);
  // A failed APK leaves the run red although the desktop nightly is out.
  assert.equal((await follow([[{ ...broken, name: 'Build Android APK' }, published]], { issues })).result, 'published');
  assert.deepEqual(await follow([[passed, unpublished]], { issues, conclusion: 'success' }), { result: 'nothing', writes: [] });
});

test('a nightly someone cancelled is left alone', async () => {
  const stopped = { ...broken, id: 5, conclusion: 'cancelled' };
  assert.deepEqual(await follow([[stopped, unpublished]], { conclusion: 'cancelled' }), { result: 'cancelled', writes: [] });
  assert.deepEqual(await follow([[stopped, unpublished]]), { result: 'cancelled', writes: [] });
});

test('a job that ran out of time counts as a failure, although GitHub calls it cancelled', async () => {
  assert.equal((await follow([[slow, unpublished]], { conclusion: 'cancelled' })).result, 'rerun');
  const { result, writes } = await follow([[slow, unpublished], [slow, unpublished]], { conclusion: 'cancelled' });
  assert.equal(result, 'reported');
  assert.match(writes[0][2].body, /ran out of time/);
});

test('logs of past failures name the test, lint, or advisory', () => {
  const stamp = '2026-12-29T00:05:00.1234567Z ';
  const cases = {
    '  RETRY ui.dictionary: Screenshots saved to: /tmp': 'ui.dictionary (failed, then passed on its own retry)',
    '  FAIL  ui.content-surfaces [11.32s]': 'ui.content-surfaces',
    'Real-session Playwright failure diagnostics: phone: send-phrase.spec.mjs:9 The send phrase assertion:39': 'phone: send-phrase.spec.mjs:9 The send phrase assertion:39',
    '\u001b[1m\u001b[31merror\u001b[0m: unnecessary closure used with `bool::then`': 'unnecessary closure used with `bool::then`',
    '✖ returns the text after stop (513.150245ms)': 'returns the text after stop',
    'test core::hyprland::tests::focus ... FAILED': 'core::hyprland::tests::focus',
    '##[error]Blocking advisory RUSTSEC-2026-0724 in zbus: A message': 'RUSTSEC-2026-0724 in zbus',
  };
  for (const [line, expected] of Object.entries(cases)) assert.deepEqual(failuresInLog(`${stamp}ok\n${stamp}${line}\n`), [expected]);
  assert.deepEqual(failuresInLog('  PASS  ui.dictionary [6.12s]\nerror: could not compile `verenu` (lib)\n✖ failing tests:\n'), []);
});

test('a scheduled start builds only while the day still needs a nightly', () => {
  const now = Date.parse('2026-12-29T18:00:00Z');
  const base = { event: 'schedule', now, runId: 50, masterSha: 'b'.repeat(40), releases: [], runs: [] };
  const due = change => nightlyDue({ ...base, ...change }).due;
  const release = (tag_name, published_at) => ({ tag_name, published_at, draft: false });
  const run = change => ({ id: 40, status: 'completed', conclusion: 'failure', head_sha: 'a'.repeat(40), updated_at: '2026-12-29T15:00:00Z', ...change });
  assert.equal(due({}), true);
  assert.equal(due({ releases: [release('Verenu-0.21.0-nightly.20261229', '2026-12-29T16:00:00Z')] }), false);
  assert.equal(due({ releases: [release('Verenu-0.21.0-nightly.20261228', '2026-12-28T16:00:00Z')] }), true);
  assert.equal(due({ releases: [release('Verenu-0.21.0', '2026-12-29T16:00:00Z')] }), true, 'a stable release is not a nightly');
  assert.equal(due({ releases: [release('Verenu-0.21.0-nightly.20261229', '2026-12-29T16:00:00Z')], event: 'workflow_dispatch' }), true);
  // Master changed since the failure, so this start may contain the fix.
  assert.equal(due({ runs: [run()] }), true);
  assert.equal(due({ runs: [run({ head_sha: base.masterSha })] }), false);
  assert.equal(due({ runs: [run({ updated_at: '2026-12-29T17:59:00Z' })] }), false, 'the follow-up may be about to rerun it');
  assert.equal(due({ runs: [run({ status: 'queued', conclusion: null })] }), false);
  assert.equal(due({ runs: [run({ id: 50, status: 'in_progress', conclusion: null })] }), true, 'a run does not wait for itself');
});

test('the nightly starts several times a morning, away from the full hour', () => {
  const { on, jobs } = workflow('morning-release.yml');
  assert.ok(on.schedule.length > 1);
  for (const { cron, timezone } of on.schedule) {
    assert.notEqual(Number(cron.split(' ')[0]), 0);
    assert.equal(timezone, 'America/Vancouver');
  }
  const steps = jobs.prepare.steps;
  assert.ok(steps.findIndex(step => step.id === 'gate') < steps.findIndex(step => step.id === 'changes'));
  assert.equal(steps.find(step => step.id === 'changes').if, "steps.gate.outputs.due == 'true'");
  // Everything after that depends on `changes`, so a skipped start does nothing.
  for (const step of steps.slice(steps.findIndex(item => item.id === 'changes') + 1)) assert.match(step.if, /steps\.changes\.outputs\.should_release == 'true'/, step.name);
});

test('only checks that cannot depend on the version are reused, and only by exact name', () => {
  const pr = workflow('pr-checks.yml').jobs;
  const names = new Set([pr['dependency-audits'].name, pr['linux-regressions'].name,
    ...matrices['rust-partitions'].map(({ os, check }) => `${{ all: 'Rust and native checks', clippy: 'Rust lint', test: 'Rust tests', 'dev-session': 'Rust dev-session bridge tests' }[check]} (${os})`)]);
  for (const text of ['Rust and native checks', 'Rust lint']) assert.ok(pr['rust-partitions'].name.includes(`'${text}'`));
  const covers = Object.values(checks).flat().map(check => check.covers).filter(Boolean);
  for (const name of covers) assert.ok(names.has(name), name);

  const everything = { audits: true, linux: true, rust: checks.rust.map(({ row }) => row) };
  assert.deepEqual(planNightly(new Set()), everything);
  assert.deepEqual(planNightly(new Set(['CI required', 'Rust tests (windows-latest)', 'Fast regression suites (ui)'])), everything);
  assert.deepEqual(planNightly(names), { audits: false, linux: false, rust: [{ os: 'windows-latest', check: 'test' }] });

  const release = workflow('release-quality.yml').jobs;
  assert.equal(release['dependency-audits'].if, 'fromJSON(inputs.checks).audits');
  assert.equal(release.linux.if, 'fromJSON(inputs.checks).linux');
  assert.equal(release.rust.strategy.matrix.include, '${{ fromJSON(inputs.checks).rust }}');
  for (const job of ['fast', 'session-backend', 'owned', 'rust']) assert.equal(release[job].if, undefined, `${job} always runs`);
});

test('a result counts only from a push of the same commit to master', async () => {
  const run = change => ({ id: 1, head_sha: 'abc', event: 'push', head_branch: 'master', ...change });
  const read = async runs => [...await passedOnMaster({
    json: async () => ({ workflow_runs: runs }),
    list: async () => [{ name: 'Dependency audits', conclusion: 'success' }, { name: 'Rust and native checks (macos-latest)', conclusion: 'cancelled' }],
  }, 'abc')];
  assert.deepEqual(await read([run()]), ['Dependency audits']);
  for (const change of [{ head_sha: 'def' }, { event: 'pull_request' }, { head_branch: 'other' }]) assert.deepEqual(await read([run(change)]), []);
});

test('an advisory stops the nightly only if the last one did not have it', () => {
  const cargo = rustAdvisories({ vulnerabilities: { list: [{ advisory: { id: 'RUSTSEC-2026-0724', title: 'D-Bus' }, package: { name: 'zbus', version: '5.19.0' } }] } });
  assert.deepEqual(compareAdvisories(cargo, cargo), { added: [], known: cargo });
  assert.deepEqual(compareAdvisories(cargo, []), { added: cargo, known: [] });
  const via = (severity, id) => ({ name: 'left-pad', severity, title: 'Bad', url: `https://github.com/advisories/${id}` });
  const npm = npmAdvisories({ vulnerabilities: { 'left-pad': { via: [via('high', 'GHSA-1'), via('low', 'GHSA-2')] }, parent: { via: ['left-pad'] } } });
  assert.deepEqual(npm.map(({ id }) => id), ['GHSA-1']);
  // A broken report must not read as "no advisories".
  assert.throws(() => rustAdvisories({}));
  assert.throws(() => npmAdvisories({ error: { code: 'ENOAUDIT' } }));
});

test('GitHub hiccups are retried for reads and never for writes', async () => {
  let calls = 0;
  const client = statuses => githubClient({ repository: 'o/r', token: 't', wait: async () => {}, send: async () => new Response('{"ok":true}', { status: statuses[calls++] ?? 200 }) });
  assert.deepEqual(await client([502, 503]).json('x'), { ok: true });
  assert.equal(calls, 3);
  calls = 0;
  await assert.rejects(client([404]).json('x'), { status: 404 });
  assert.equal(calls, 1);
  calls = 0;
  await assert.rejects(client([502]).send('POST', 'x'), { status: 502 });
  assert.equal(calls, 1);
});

test('the follow-up runs after every attempt, by the nightly\'s exact name', () => {
  const follow = workflow('nightly-follow-up.yml');
  assert.deepEqual(follow.on.workflow_run.workflows, [workflow('morning-release.yml').name]);
  assert.equal(follow.jobs['follow-up'].if, undefined);
  assert.equal(workflow('morning-release.yml').jobs.publish.name, published.name);
});

test('Android can never hold back the desktop nightly, and every other job can', () => {
  const { publish, 'arch-package': arch } = workflow('morning-release.yml').jobs;
  assert.doesNotMatch(publish.if, /android/i);
  for (const job of ['build', 'verify', 'arch-package']) assert.ok(publish.if.includes(`needs.${job}.result == 'success'`));
  assert.ok(!arch.needs.includes('android'));
});

test('a new Rust release cannot change what CI checks until the pin is raised', () => {
  const texts = ['workflows/pr-checks.yml', 'workflows/release-quality.yml', 'workflows/morning-release.yml', 'actions/regression-checks/action.yml', 'actions/session-backend/action.yml']
    .map(file => fs.readFileSync(path.join(root, '.github', file), 'utf8'));
  const versions = new Set(texts.flatMap(text => [...text.matchAll(/dtolnay\/rust-toolchain@(\S+)/g)].map(match => match[1])));
  versions.delete('1.99.1'); // Windows, see the ort-sys comment in the workflows.
  assert.equal(versions.size, 1);
  assert.match([...versions][0], /^\d+\.\d+\.\d+$/);
});
