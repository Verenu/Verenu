import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { baseRef, changedFiles, isRustInput, root, rustFingerprint, sourceFileChanges, sourceIdentity, sourceSnapshot } from '../../scripts/verification/identity.mjs';
test('uncommitted edits, additions and deletions invalidate source identity', () => {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'verenu-identity-'));
  const git = (...args) => execFileSync('git', args, { cwd: directory, stdio: 'ignore' });
  try {
    git('init'); git('config', 'user.name', 'Fixture'); git('config', 'user.email', 'fixture@invalid');
    fs.writeFileSync(path.join(directory, 'source.txt'), 'before'); git('add', 'source.txt'); git('commit', '-m', 'fixture');
    const initial = sourceIdentity(directory);
    fs.writeFileSync(path.join(directory, 'source.txt'), 'after');
    assert.notEqual(sourceIdentity(directory).fingerprint, initial.fingerprint);
    fs.writeFileSync(path.join(directory, 'source.txt'), 'before');
    assert.equal(sourceIdentity(directory).fingerprint, initial.fingerprint);
    fs.writeFileSync(path.join(directory, 'new.txt'), 'new');
    assert.notEqual(sourceIdentity(directory).fingerprint, initial.fingerprint);
    fs.unlinkSync(path.join(directory, 'new.txt')); fs.unlinkSync(path.join(directory, 'source.txt'));
    assert.notEqual(sourceIdentity(directory).fingerprint, initial.fingerprint);
  } finally { fs.rmSync(directory, { recursive: true, force: true }); }
});

test('source diagnostics show changed repository paths and digests without source contents', () => {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'verenu-identity-diagnostic-'));
  const git = (...args) => execFileSync('git', args, { cwd: directory, stdio: 'ignore' });
  try {
    git('init'); git('config', 'user.name', 'Fixture'); git('config', 'user.email', 'fixture@invalid');
    const secretSource = 'PRIVATE_SOURCE_TEXT_FOR_DIAGNOSTIC_TEST';
    fs.writeFileSync(path.join(directory, 'source.txt'), secretSource); git('add', 'source.txt'); git('commit', '-m', 'fixture');
    const before = sourceSnapshot(directory);
    assert.equal(before.identity.fingerprint, sourceIdentity(directory).fingerprint);
    fs.writeFileSync(path.join(directory, 'source.txt'), 'changed source');
    fs.writeFileSync(path.join(directory, 'generated.txt'), 'generated source');
    const after = sourceSnapshot(directory);
    assert.equal(after.identity.fingerprint, sourceIdentity(directory).fingerprint);
    const changes = sourceFileChanges(before.files, after.files);
    const summarize = file => ({ state: file.state, mode: file.mode, type: file.type, sha256: file.sha256 });
    const previousSource = before.files.find(file => file.path === 'source.txt');
    const currentSource = after.files.find(file => file.path === 'source.txt');
    const generatedSource = after.files.find(file => file.path === 'generated.txt');

    assert.deepEqual(changes, {
      count: 2,
      files: [
        { path: 'generated.txt', before: null, after: summarize(generatedSource) },
        { path: 'source.txt', before: summarize(previousSource), after: summarize(currentSource) },
      ],
      truncated: false,
    });
    assert.equal(JSON.stringify(changes).includes(secretSource), false);
  } finally { fs.rmSync(directory, { recursive: true, force: true }); }
});

test('changed files compare with origin when the base has no local branch', () => {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'verenu-identity-base-'));
  const git = (...args) => execFileSync('git', args, { cwd: directory, stdio: 'ignore' });
  try {
    git('init', '--initial-branch=task'); git('config', 'user.name', 'Fixture'); git('config', 'user.email', 'fixture@invalid');
    fs.writeFileSync(path.join(directory, 'source.txt'), 'before'); git('add', 'source.txt'); git('commit', '-m', 'fixture');
    assert.throws(() => baseRef('master', directory), /git fetch origin/);
    git('update-ref', 'refs/remotes/origin/master', 'HEAD');
    fs.writeFileSync(path.join(directory, 'source.txt'), 'after');
    assert.deepEqual(changedFiles('master', directory), ['source.txt']);
    git('branch', 'master');
    assert.equal(baseRef('master', directory), 'master');
  } finally { fs.rmSync(directory, { recursive: true, force: true }); }
});

test('only Rust inputs change the compiled fingerprint', () => {
  const file = (name, sha256) => ({ path: name, state: 'present', mode: '33188', type: 'file', sha256 });
  const files = [file('src-tauri/src/lib.rs', 'a'), file('src/App.svelte', 'a'), file('docs/TESTING.md', 'a')];
  const initial = rustFingerprint(files);
  assert.match(initial, /^[a-f0-9]{64}$/);
  assert.equal(rustFingerprint([files[0], file('src/App.svelte', 'b'), file('docs/TESTING.md', 'b')]), initial);
  assert.notEqual(rustFingerprint([file('src-tauri/src/lib.rs', 'b'), files[1], files[2]]), initial);
  assert.notEqual(rustFingerprint([...files, file('src-tauri/src/new.rs', 'a')]), initial);
  assert.notEqual(rustFingerprint(files.slice(1)), initial);
  assert.notEqual(rustFingerprint([{ ...files[0], mode: '33261' }, ...files.slice(1)]), initial);
});

test('every file the Rust crate embeds is a Rust input', () => {
  const rustFiles = sourceSnapshot().files.map(file => file.path).filter(name => /^src-tauri\/.*\.rs$/.test(name) && fs.existsSync(path.join(root, name)));
  const embedded = rustFiles.flatMap(name => [...fs.readFileSync(path.join(root, name), 'utf8')
    .matchAll(/\b(?:include|include_str|include_bytes)!\s*\(\s*"([^"]+)"/g)]
    .map(match => path.relative(root, path.resolve(root, path.dirname(name), match[1])).split(path.sep).join('/')));
  assert.ok(embedded.some(name => !name.startsWith('src-tauri/')), 'expected embedded files outside src-tauri');
  assert.deepEqual(embedded.filter(name => !isRustInput(name)), []);
});
