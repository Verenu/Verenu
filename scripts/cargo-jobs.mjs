#!/usr/bin/env node
// Run Cargo with a job count that fits what this machine has free, and queue
// the memory-hungry app crate behind a machine-wide slot (rustc-app-slot.sh).
//
// Cargo starts one job per CPU, and cannot see that other worktrees are
// building too. Ten agents on 12 CPUs then compete for CPU and swap. An idle
// machine still gets every CPU. CI and an explicit CARGO_BUILD_JOBS win.
//
//   node scripts/cargo-jobs.mjs test --manifest-path src-tauri/Cargo.toml
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

// The count is fixed when Cargo starts, so a busy minute must not leave a long
// build with one job. Low memory still can.
const MINIMUM_FOR_CPU = 3;
// Dependencies average about 0.35 GB per rustc, the app crate about 3 GB.
const BYTES_PER_JOB = 1024 ** 3;
const BYTES_PER_APP_BUILD = 8 * 1024 ** 3;
const appSlotWrapper = fileURLToPath(new URL('./rustc-app-slot.sh', import.meta.url));

export function cargoJobs({ cpus, load, availableBytes }) {
  const byCpu = Math.max(MINIMUM_FOR_CPU, Math.floor(cpus - load));
  const byMemory = Math.floor(availableBytes / BYTES_PER_JOB);
  return Math.max(1, Math.min(cpus, byCpu, byMemory));
}

/** How many copies of the app crate may compile at once, machine-wide. */
export function appBuildSlots(totalBytes) {
  return Math.max(1, Math.floor(totalBytes / BYTES_PER_APP_BUILD));
}

/** Environment additions for a child that may run Cargo; empty when the caller already decided. */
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
