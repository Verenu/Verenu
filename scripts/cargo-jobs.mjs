#!/usr/bin/env node
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const MINIMUM_FOR_CPU = 3;
const BYTES_PER_JOB = 1024 ** 3;
const BYTES_PER_APP_BUILD = 8 * 1024 ** 3;
const appSlotWrapper = fileURLToPath(new URL('./rustc-app-slot.sh', import.meta.url));

export function cargoJobs({ cpus, load, availableBytes }) {
  const byCpu = Math.max(MINIMUM_FOR_CPU, Math.floor(cpus - load));
  const byMemory = Math.floor(availableBytes / BYTES_PER_JOB);
  return Math.max(1, Math.min(cpus, byCpu, byMemory));
}

export function appBuildSlots(totalBytes) {
  return Math.max(1, Math.floor(totalBytes / BYTES_PER_APP_BUILD));
}

export function cargoJobsEnvironment(environment = process.env, machine = undefined) {
  if (environment.CI) return {};
  // Leave an existing wrapper such as sccache, or an empty value that turns wrappers off.
  const slots = process.platform === 'linux' && environment.RUSTC_WRAPPER === undefined
    ? { RUSTC_WRAPPER: appSlotWrapper, VERENU_APP_BUILD_SLOTS: environment.VERENU_APP_BUILD_SLOTS || String(appBuildSlots(os.totalmem())) }
    : {};
  if (environment.CARGO_BUILD_JOBS) return slots;
  // loadavg is always 0 on Windows, so only memory limits the count there.
  // macOS counts only untouched pages as free, so only load limits it there.
  const availableBytes = process.platform === 'darwin' ? os.totalmem() : os.freemem();
  const jobs = cargoJobs(machine ?? { cpus: os.availableParallelism(), load: os.loadavg()[0], availableBytes });
  return { ...slots, CARGO_BUILD_JOBS: String(jobs) };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const limit = cargoJobsEnvironment();
  if (limit.CARGO_BUILD_JOBS) console.error(`cargo: using ${limit.CARGO_BUILD_JOBS} build jobs${limit.VERENU_APP_BUILD_SLOTS ? `; the verenu crate may wait while ${limit.VERENU_APP_BUILD_SLOTS} other worktrees compile it` : ''}`);
  const child = spawn('cargo', process.argv.slice(2), { stdio: 'inherit', env: { ...process.env, ...limit } });
  child.on('error', (error) => { console.error(error.message); process.exitCode = 1; });
  child.on('exit', (code, signal) => { if (signal) process.kill(process.pid, signal); else process.exitCode = code ?? 1; });
}
