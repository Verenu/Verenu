import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import YAML from 'yaml';
import { root } from '../../scripts/verification/identity.mjs';
import { neverGotRunner, retryUnacquired } from '../../scripts/ci/retry-unacquired-runners.mjs';

const notAcquired = [
  { message: 'The job was not acquired by Runner of type hosted even after multiple attempts' },
  { message: 'Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times.' },
];
const waiting = { id: 1, name: 'Build macos installers', conclusion: 'cancelled', runner_name: '', steps: [] };
const passed = { id: 2, name: 'Build linux installers', conclusion: 'success', runner_name: 'GitHub Actions 1', steps: [{}] };
const skipped = { id: 3, name: 'Publish nightly release', conclusion: 'skipped', runner_name: '', steps: [] };
const broken = { id: 4, name: 'Release Rust lint', conclusion: 'failure', runner_name: 'GitHub Actions 2', steps: [{}] };

function fake(attempts) {
  const calls = { reruns: 0, reads: 0 };
  return {
    calls,
    options: {
      runId: 9,
      attempt: 1,
      wait: async () => {},
      log: () => {},
      api: {
        jobs: async (_, attempt) => attempts[Math.min(attempt, attempts.length) - 1],
        annotations: async id => (id === waiting.id ? notAcquired : [{ message: 'Process completed with exit code 101.' }]),
        rerunFailed: async () => { calls.reruns += 1; },
        run: async () => {
          calls.reads += 1;
          // First read fails, then GitHub still reports the old attempt, then the new one.
          if (calls.reads === 1) throw new Error('HTTP 502');
          if (calls.reads === 2) return { run_attempt: calls.reruns, status: 'completed' };
          return { run_attempt: calls.reruns + 1, status: 'completed' };
        },
      },
    },
  };
}

test('only a job GitHub never assigned counts as missing a runner', () => {
  assert.equal(neverGotRunner(waiting, notAcquired), true);
  assert.equal(neverGotRunner(waiting, [{ message: 'The run was canceled by @someone.' }]), false);
  assert.equal(neverGotRunner({ ...waiting, runner_name: 'GitHub Actions 3', steps: [{}] }, notAcquired), false);
  assert.equal(neverGotRunner(broken, []), false);
});

test('missing runners are retried until the run passes', async () => {
  const { calls, options } = fake([[waiting, passed, skipped], [waiting, passed, skipped], [passed]]);
  assert.equal(await retryUnacquired(options), 'passed');
  assert.equal(calls.reruns, 2);
});

test('a real failure is never retried, even beside a missing runner', async () => {
  const first = fake([[waiting, broken, skipped]]);
  assert.equal(await retryUnacquired(first.options), 'real-failure');
  assert.equal(first.calls.reruns, 0);
  const later = fake([[waiting, skipped], [broken, skipped]]);
  assert.equal(await retryUnacquired(later.options), 'real-failure');
  assert.equal(later.calls.reruns, 1);
});

test('retries stop at the limit', async () => {
  const { calls, options } = fake([[waiting]]);
  assert.equal(await retryUnacquired({ ...options, maxReruns: 3 }), 'exhausted');
  assert.equal(calls.reruns, 3);
});

test('the retry workflow follows the nightly by its exact name', () => {
  const read = name => YAML.parse(fs.readFileSync(path.join(root, '.github/workflows', name), 'utf8'));
  const retry = read('nightly-runner-retry.yml');
  assert.deepEqual(retry.on.workflow_run.workflows, [read('morning-release.yml').name]);
  assert.match(retry.jobs.retry.if, /run_attempt == 1/);
});
