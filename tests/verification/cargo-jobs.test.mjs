import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { appBuildSlots, cargoJobs, cargoJobsEnvironment } from '../../scripts/cargo-jobs.mjs';

const GB = 1024 ** 3;
test('job count follows free CPU and memory', () => {
  assert.equal(cargoJobs({ cpus: 12, load: 0, availableBytes: 24 * GB }), 12);
  assert.equal(cargoJobs({ cpus: 12, load: 5.5, availableBytes: 24 * GB }), 6);
  assert.equal(cargoJobs({ cpus: 12, load: 67, availableBytes: 24 * GB }), 3);
  assert.equal(cargoJobs({ cpus: 12, load: 0, availableBytes: 5 * GB }), 5);
  assert.equal(cargoJobs({ cpus: 12, load: 0, availableBytes: 0 }), 1);
  assert.equal(cargoJobs({ cpus: 2, load: 9, availableBytes: 8 * GB }), 2);
});

test('an explicit job count and CI are left alone', () => {
  const busy = { cpus: 12, load: 67, availableBytes: 4 * GB };
  assert.equal(cargoJobsEnvironment({}, busy).CARGO_BUILD_JOBS, '3');
  assert.equal('CARGO_BUILD_JOBS' in cargoJobsEnvironment({ CARGO_BUILD_JOBS: '8' }, busy), false);
  assert.deepEqual(cargoJobsEnvironment({ CI: 'true' }, busy), {});
  for (const wrapper of ['sccache', '']) assert.equal('RUSTC_WRAPPER' in cargoJobsEnvironment({ RUSTC_WRAPPER: wrapper }, busy), false);
});

test('app build slots scale with installed memory', () => {
  assert.equal(appBuildSlots(30 * GB), 3);
  assert.equal(appBuildSlots(4 * GB), 1);
});

const linux = { skip: process.platform !== 'linux' };
const wrapper = path.resolve('scripts/rustc-app-slot.sh');
function slotFixture(slots) {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'verenu-app-slot-'));
  const env = { ...process.env, VERENU_APP_SLOT_DIR: directory, VERENU_APP_BUILD_SLOTS: String(slots) };
  const log = path.join(directory, 'log');
  // Stands in for rustc: records when it starts and stops.
  const start = (crate) => {
    const child = spawn(wrapper, ['sh', '-c', `echo start >> ${log}; sleep 0.4; echo end >> ${log}`, 'rustc', '--crate-name', crate], { env });
    return Object.assign(new Promise((resolve) => child.once('exit', resolve)), { child });
  };
  const peak = () => fs.readFileSync(log, 'utf8').trim().split('\n').reduce(({ now, most }, line) => {
    const next = now + (line === 'start' ? 1 : -1);
    return { now: next, most: Math.max(most, next) };
  }, { now: 0, most: 0 }).most;
  return { directory, env, start, peak, clean: () => fs.rmSync(directory, { recursive: true, force: true }) };
}

test('the app crate waits for a slot and other crates do not', linux, async () => {
  const one = slotFixture(1); const two = slotFixture(2); const other = slotFixture(1);
  try {
    assert.deepEqual(await Promise.all([one.start('verenu'), one.start('verenu')]), [0, 0]);
    assert.equal(one.peak(), 1);
    await Promise.all([1, 2, 3, 4].map(() => two.start('verenu')));
    assert.equal(two.peak(), 2);
    await Promise.all(['serde', 'serde', 'serde'].map((crate) => other.start(crate)));
    assert.deepEqual(fs.readdirSync(other.directory), ['log']);
  } finally { one.clean(); two.clean(); other.clean(); }
});

test('a killed compiler frees its slot and exit codes pass through', linux, async () => {
  const fixture = slotFixture(1);
  try {
    const blocked = spawn(wrapper, ['sh', '-c', 'echo held; exec sleep 60', 'rustc', '--crate-name', 'verenu'], { env: fixture.env, stdio: ['ignore', 'pipe', 'ignore'], detached: true });
    await new Promise((resolve) => blocked.stdout.once('data', resolve));
    const slot = path.join(fixture.directory, 'slot-1');
    assert.equal(spawnSync('flock', ['-n', slot, 'true']).status, 1, 'the running compiler holds the slot');
    process.kill(-blocked.pid, 'SIGKILL');
    await new Promise((resolve) => blocked.once('exit', resolve));
    const next = spawnSync(wrapper, ['sh', '-c', 'exit 7', 'rustc', '--crate-name', 'verenu'], { env: fixture.env, timeout: 5000 });
    assert.equal(next.status, 7);
  } finally { fixture.clean(); }
});

test('a slot keeps inherited descriptors, and bad setup never blocks a build', linux, () => {
  const fixture = slotFixture(1);
  try {
    // Cargo passes its jobserver to rustc on inherited descriptors.
    const jobserver = path.join(fixture.directory, 'jobserver');
    const compile = (env, command) => spawnSync('sh', ['-c', `exec 9>"${jobserver}"; exec "$@"`, 'sh', wrapper, 'sh', '-c', command, 'rustc', '--crate-name', 'verenu'], { env: { ...fixture.env, ...env }, timeout: 5000 });
    assert.equal(compile({}, 'echo token >&9').status, 0);
    assert.equal(fs.readFileSync(jobserver, 'utf8'), 'token\n');
    for (const env of [{ VERENU_APP_BUILD_SLOTS: '0' }, { VERENU_APP_BUILD_SLOTS: '00' }, { VERENU_APP_BUILD_SLOTS: 'x' }, { VERENU_APP_SLOT_DIR: '/dev/null/missing' }]) assert.equal(compile(env, 'exit 7').status, 7);
  } finally { fixture.clean(); }
});

test('the wrapper passes arguments and the exit code through', () => {
  const run = (...args) => spawnSync(process.execPath, ['scripts/cargo-jobs.mjs', ...args], { encoding: 'utf8' });
  const version = run('--version');
  assert.equal(version.status, 0);
  assert.match(version.stdout, /^cargo /);
  assert.notEqual(run('not-a-cargo-command').status, 0);
});
