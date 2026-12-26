import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { chooseStore, dependencyUnits, restore, save, storeKey } from '../../scripts/cargo-seed.mjs';

const hash = (digit) => digit.repeat(16);
function unit(build, crate, id, finished = true) {
  const directory = path.join(build, crate, id);
  fs.mkdirSync(path.join(directory, 'out'), { recursive: true });
  fs.writeFileSync(path.join(directory, 'out', `lib${crate}.rlib`), `${crate}-${id}`);
  // Cargo leaves an empty fingerprint behind when a compile does not finish.
  fs.mkdirSync(path.join(directory, 'fingerprint'));
  fs.writeFileSync(path.join(directory, 'fingerprint', `lib-${crate}.json`), '{}');
  fs.writeFileSync(path.join(directory, 'fingerprint', `lib-${crate}`), finished ? hash('f') : '');
}
// Reflinks need a copy-on-write filesystem, so probe where the checkout lives.
const parent = path.resolve('test-results');
fs.mkdirSync(parent, { recursive: true });
const probe = path.join(parent, `reflink-${process.pid}`);
fs.writeFileSync(probe, 'x');
const reflink = process.platform === 'linux' && spawnSync('cp', ['--reflink=always', probe, `${probe}-copy`]).status === 0;
fs.rmSync(probe, { force: true }); fs.rmSync(`${probe}-copy`, { force: true });

test('only finished third-party units are shared', () => {
  const build = fs.mkdtempSync(path.join(os.tmpdir(), 'verenu-seed-'));
  try {
    unit(build, 'serde', hash('a')); unit(build, 'serde', hash('b'), false);
    unit(build, 'verenu', hash('c')); unit(build, 'tauri-runtime-wry', hash('d'));
    assert.deepEqual(dependencyUnits(build), [`serde/${hash('a')}`]);
    assert.deepEqual(dependencyUnits(path.join(build, 'missing')), []);
  } finally { fs.rmSync(build, { recursive: true, force: true }); }
});

test('a changed lockfile falls back to the newest store from the same compiler', () => {
  const key = storeKey('rustc 1', 'lock 1');
  const stores = [{ name: storeKey('rustc 1', 'lock 0'), mtimeMs: 1 }, { name: storeKey('rustc 1', 'lock 2'), mtimeMs: 2 }, { name: storeKey('rustc 2', 'lock 1'), mtimeMs: 3 }];
  assert.equal(chooseStore(stores, key), stores[1].name);
  assert.equal(chooseStore([...stores, { name: key, mtimeMs: 0 }], key), key);
  assert.equal(chooseStore([stores[2]], key), null);
});

test('units round-trip with exact timestamps and never overwrite an existing build', { skip: !reflink && 'filesystem has no reflink support' }, () => {
  const directory = fs.mkdtempSync(path.join(parent, 'seed-'));
  try {
    const base = path.join(directory, 'store'); fs.mkdirSync(base);
    const first = path.join(directory, 'first'); const second = path.join(directory, 'second');
    const key = storeKey('rustc 1', 'lock 1');
    unit(path.join(first, 'debug', 'build'), 'serde', hash('a'));
    unit(path.join(first, 'debug', 'build'), 'verenu', hash('b'));
    assert.equal(save({ target: first, base, key }), 1);
    assert.equal(save({ target: first, base, key }), 0);
    assert.equal(restore({ target: second, base, key }), 1);
    const file = path.join('debug', 'build', 'serde', hash('a'), 'out', 'libserde.rlib');
    assert.equal(fs.statSync(path.join(second, file), { bigint: true }).mtimeNs, fs.statSync(path.join(first, file), { bigint: true }).mtimeNs);
    assert.equal(fs.existsSync(path.join(second, 'debug', 'build', 'verenu')), false);
    assert.deepEqual(fs.readdirSync(path.join(second, 'debug')), ['build']);
    assert.equal(restore({ target: second, base, key }), 0);
    for (const lock of ['2', '3', '4']) { save({ target: first, base, key: storeKey('rustc 1', lock) }); }
    assert.equal(fs.readdirSync(base).length, 2);
  } finally { fs.rmSync(directory, { recursive: true, force: true }); }
});

test('a seeded worktree does not refer to the worktree that built the units', { skip: !reflink && 'filesystem has no reflink support' }, () => {
  const directory = fs.mkdtempSync(path.join(parent, 'seed-'));
  try {
    const base = path.join(directory, 'store'); fs.mkdirSync(base);
    const targets = ['first', 'second', 'third'].map((name) => path.join(directory, name));
    const key = storeKey('rustc 1', 'lock 1');
    const id = path.join('debug', 'build', 'tauri', hash('a'));
    const list = path.join(id, 'out', 'permission-files');
    const listing = (target) => JSON.stringify([path.join(target, id, 'out', 'default.toml')]);
    unit(path.join(targets[0], 'debug', 'build'), 'tauri', hash('a'));
    fs.mkdirSync(path.join(targets[0], id, 'run'));
    fs.writeFileSync(path.join(targets[0], id, 'run', 'root-output'), path.join(targets[0], id, 'out'));
    fs.writeFileSync(path.join(targets[0], list), listing(targets[0]));
    unit(path.join(targets[0], 'debug', 'build'), 'moved', hash('b'));
    fs.mkdirSync(path.join(targets[0], 'debug', 'build', 'moved', hash('b'), 'run'));
    fs.writeFileSync(path.join(targets[0], 'debug', 'build', 'moved', hash('b'), 'run', 'root-output'), '/elsewhere/out');
    const built = fs.statSync(path.join(targets[0], list), { bigint: true }).mtimeNs;
    assert.equal(save({ target: targets[0], base, key }), 1, 'a unit from an unknown location is not shared');
    fs.rmSync(targets[0], { recursive: true });
    assert.equal(restore({ target: targets[1], base, key }), 1);
    assert.equal(fs.readFileSync(path.join(targets[1], list), 'utf8'), listing(targets[1]));
    const drift = built - fs.statSync(path.join(targets[1], list), { bigint: true }).mtimeNs;
    assert.ok(drift >= 0n && drift < 10_000n, `timestamp moved by ${drift}ns`);
    // A seeded worktree can fill a new store in turn.
    const next = storeKey('rustc 1', 'lock 2');
    assert.equal(save({ target: targets[1], base, key: next }), 1);
    assert.equal(restore({ target: targets[2], base, key: next }), 1);
    assert.equal(fs.readFileSync(path.join(targets[2], list), 'utf8'), listing(targets[2]));
  } finally { fs.rmSync(directory, { recursive: true, force: true }); }
});
