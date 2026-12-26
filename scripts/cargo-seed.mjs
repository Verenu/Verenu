#!/usr/bin/env node
// Share compiled third-party crates between worktrees on this machine.
//
// Each worktree has its own Cargo target directory, so every new one used to
// compile the same ~750 dependencies again. This keeps finished dependency
// units in one store and clones them into a new target directory with
// copy-on-write, which takes no extra disk until a file changes. Cargo still
// checks each unit's own fingerprint and rebuilds anything that does not match.
//
// This needs the build layout that keeps each unit in its own directory, which
// Cargo 1.100 uses by default and 1.99 does not. Older Cargo builds as before.
//
//   npm run cargo:seed            fill an empty target directory from the store
//   npm run cargo:seed -- --save  add this worktree's finished units to the store
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash, randomUUID } from 'node:crypto';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
// Path crates embed this worktree's location, so another worktree cannot use them.
const localCrates = new Set(['verenu', 'tauri-runtime-wry']);
const keepStores = 2;
const lockName = '.cargo-build-lock';
// Build scripts record absolute paths into their target directory, and Tauri's
// permission lists are read again when the app builds. The store holds this
// placeholder instead, so a seeded worktree never depends on the original one.
// Compiled files still name it in debug information, which no build reads.
const placeholder = '/verenu-cargo-seed-target';

const entries = (directory) => {
  try { return fs.readdirSync(directory, { withFileTypes: true }).filter((entry) => entry.isDirectory()).map((entry) => entry.name); }
  catch { return []; }
};

/** Cargo empties a unit's fingerprint before compiling it and fills it in afterwards. */
function finished(unit) {
  try {
    const names = fs.readdirSync(path.join(unit, 'fingerprint')).filter((name) => name.endsWith('.json'));
    return names.length > 0 && names.every((name) => fs.statSync(path.join(unit, 'fingerprint', name.slice(0, -'.json'.length))).size > 0);
  } catch { return false; }
}

/** Finished third-party units as `crate/hash`, for Cargo's per-unit build layout. */
export function dependencyUnits(build) {
  return entries(build).filter((crate) => !localCrates.has(crate) && !crate.startsWith('.')).flatMap((crate) =>
    entries(path.join(build, crate))
      .filter((hash) => /^[0-9a-f]{16}$/.test(hash) && finished(path.join(build, crate, hash)))
      .map((hash) => `${crate}/${hash}`));
}

export function storeKey(rustc, lockfile) {
  const short = (value) => createHash('sha256').update(value).digest('hex').slice(0, 16);
  return `${short(rustc)}-${short(lockfile)}`;
}

/** Prefer the exact lockfile; otherwise most units of a recent one still match. */
export function chooseStore(stores, key) {
  if (stores.some((store) => store.name === key)) return key;
  const compiler = `${key.split('-')[0]}-`;
  return stores.filter((store) => store.name.startsWith(compiler)).sort((a, b) => b.mtimeMs - a.mtimeMs)[0]?.name ?? null;
}

function listStores(base) {
  return entries(base).filter((name) => /^[0-9a-f]{16}-[0-9a-f]{16}$/.test(name))
    .map((name) => ({ name, mtimeMs: fs.statSync(path.join(base, name)).mtimeMs }));
}

function clone(sources, destination) {
  // GNU cp keeps nanosecond timestamps, which Cargo compares. `always` refuses
  // to fall back to a full copy on filesystems without copy-on-write.
  for (let index = 0; index < sources.length; index += 500) {
    execFileSync('cp', ['-a', '--reflink=always', '-t', destination, '--', ...sources.slice(index, index + 500)], { stdio: ['ignore', 'ignore', 'pipe'] });
  }
}

function replacePaths(directory, from, to) {
  const found = spawnSync('grep', ['-rlIF', '-e', `${from}/`, '--', directory], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  if (found.error) throw found.error;
  if (found.status > 1) throw new Error(found.stderr || 'grep failed');
  const bytes = (value) => Buffer.from(value).toString('latin1');
  for (const file of found.stdout.split('\n').filter(Boolean)) {
    const { mtimeNs } = fs.statSync(file, { bigint: true });
    fs.writeFileSync(file, fs.readFileSync(file, 'latin1').replaceAll(bytes(`${from}/`), () => bytes(`${to}/`)), 'latin1');
    // Node cannot set exact nanoseconds. Round down, because Cargo rebuilds
    // when an input looks newer than the unit that used it.
    const seconds = Number(mtimeNs - 500n) / 1e9;
    fs.utimesSync(file, seconds, seconds);
  }
}

/** False when a build script recorded a target path other than the expected one. */
function relocatable(unit) {
  try { return fs.readFileSync(path.join(unit, 'run', 'root-output'), 'utf8').startsWith(`${placeholder}/`); }
  catch (error) { if (error.code === 'ENOENT') return true; throw error; }
}

export function save({ target, base, key }) {
  const build = path.join(target, 'debug', 'build');
  const store = path.join(base, key);
  const missing = dependencyUnits(build).filter((unit) => !fs.existsSync(path.join(store, unit)));
  const byCrate = Map.groupBy(missing, (unit) => unit.split('/')[0]);
  const staging = path.join(base, `.staging-${randomUUID()}`);
  let saved = 0;
  try {
    for (const [crate, units] of byCrate) {
      const directory = path.join(staging, crate);
      fs.mkdirSync(directory, { recursive: true });
      clone(units.map((unit) => path.join(build, unit)), directory);
    }
    if (missing.length) replacePaths(staging, target, placeholder);
    for (const [crate, units] of byCrate) {
      fs.mkdirSync(path.join(store, crate), { recursive: true });
      // A unit appears in the store complete or not at all.
      for (const unit of units.filter((name) => relocatable(path.join(staging, name)))) {
        fs.renameSync(path.join(staging, unit), path.join(store, unit));
        saved++;
      }
    }
  } finally { fs.rmSync(staging, { recursive: true, force: true }); }
  if (saved) fs.utimesSync(store, new Date(), new Date());
  for (const old of listStores(base).sort((a, b) => b.mtimeMs - a.mtimeMs).slice(keepStores)) {
    fs.rmSync(path.join(base, old.name), { recursive: true, force: true });
  }
  return saved;
}

export function restore({ target, base, key }) {
  const build = path.join(target, 'debug', 'build');
  // Never mix into a target directory that Cargo has already filled.
  if (entries(build).length) return 0;
  const chosen = chooseStore(listStores(base), key);
  if (!chosen) return 0;
  const crates = entries(path.join(base, chosen));
  const staging = path.join(target, 'debug', `.seed-${randomUUID()}`);
  try {
    fs.mkdirSync(staging, { recursive: true });
    clone(crates.map((crate) => path.join(base, chosen, crate)), staging);
    replacePaths(staging, placeholder, target);
    // Fails, and leaves everything alone, if the directory filled up meanwhile.
    fs.renameSync(staging, build);
  } finally { fs.rmSync(staging, { recursive: true, force: true }); }
  return dependencyUnits(build).length;
}

/** Run in the background so a session never waits on saving, only on restoring. */
export function runCargoSeed(mode) {
  const argv = [fileURLToPath(import.meta.url), ...(mode === 'save' ? ['--save'] : [])];
  if (mode === 'restore') spawnSync(process.execPath, argv, { stdio: 'inherit' });
  else spawn(process.execPath, argv, { stdio: 'ignore', detached: true }).unref();
}

function main(args) {
  if (process.platform !== 'linux' || process.env.CI) return 'Cargo seed: skipped (local Linux only)';
  const target = path.resolve(root, process.env.CARGO_TARGET_DIR || path.join('src-tauri', 'target'));
  const base = path.join(process.env.XDG_CACHE_HOME || path.join(os.homedir(), '.cache'), 'verenu', 'cargo-seed');
  const mode = args.includes('--save') ? 'save' : 'restore';
  if (!args.includes('--locked')) {
    if (mode === 'restore' && !fs.existsSync(base)) return 'Cargo seed: nothing saved yet';
    const profile = path.join(target, 'debug');
    if (mode === 'save' && !fs.existsSync(path.join(profile, lockName))) return 'Cargo seed: no finished build to save';
    if (!fs.existsSync(target)) {
      // `cargo clean` and backup tools look for the tag Cargo writes when it creates this directory.
      fs.mkdirSync(target, { recursive: true });
      fs.writeFileSync(path.join(target, 'CACHEDIR.TAG'), 'Signature: 8a477f597d28d172789f06886806bc55\n# This file is a cache directory tag created by cargo.\n');
    }
    fs.mkdirSync(profile, { recursive: true });
    fs.mkdirSync(base, { recursive: true });
    // Hold Cargo's own build lock so no build writes these files meanwhile. If
    // Cargo is already building here, skip instead of waiting.
    const held = spawnSync('flock', ['-n', '-E', '75', path.join(profile, lockName), 'flock', path.join(base, '.lock'),
      process.execPath, fileURLToPath(import.meta.url), ...args, '--locked'], { stdio: 'inherit' });
    if (held.error) throw held.error;
    return held.status === 75 ? 'Cargo seed: skipped, a build is running here' : null;
  }
  const rustc = execFileSync('rustc', ['-vV'], { cwd: root, encoding: 'utf8' });
  const key = storeKey(rustc, fs.readFileSync(path.join(root, 'src-tauri', 'Cargo.lock')));
  if (mode === 'save' && !dependencyUnits(path.join(target, 'debug', 'build')).length) return 'Cargo seed: nothing to save (needs Cargo 1.100 or newer)';
  const count = (mode === 'save' ? save : restore)({ target, base, key });
  return `Cargo seed: ${mode === 'save' ? 'saved' : 'reused'} ${count} dependency units`;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  // Seeding only saves time, so a failure must never break an install or build.
  try { const message = main(process.argv.slice(2)); if (message) console.log(message); }
  catch (error) { console.warn(`Cargo seed: skipped (${String(error.stderr || error.message).trim().split('\n')[0]})`); }
}
