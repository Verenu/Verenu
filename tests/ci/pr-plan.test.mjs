import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import YAML from 'yaml';
import { git, isRustInput, root } from '../../scripts/verification/identity.mjs';
import { areasOf, gateProblems, matrices, plan, platformFiles, switches } from '../../scripts/ci/pr-plan.mjs';

const jobs = YAML.parse(fs.readFileSync(path.join(root, '.github/workflows/pr-checks.yml'), 'utf8')).jobs;
const tracked = git(['ls-files', '-z']).split('\0').filter(Boolean);
const names = result => [
  ...switches.filter(job => result.run[job]),
  ...Object.entries(result.matrix).flatMap(([job, rows]) => rows.map(row => `${job}:${row.label ?? `${row.os}${row.check ? `/${row.check}` : ''}`}`)),
];
const full = names(plan(null));

test('documentation runs none of the optional jobs', () => {
  const result = plan(['README.md', 'docs/CHANGELOG.md', 'docs/ARCHITECTURE.md', 'installers/0.20.0/README.md']);
  assert.deepEqual(names(result), []);
  assert.deepEqual(result.areas, ['docs']);
});

test('frontend changes keep the browser tests and skip Windows, macOS, ARM64, Android and Rust tests', () => {
  const run = names(plan(['src/App.svelte', 'docs/CHANGELOG.md']));
  for (const job of ['frontend', 'owned-sessions', 'session-backend', 'fast-partitions:ui', 'fast-partitions:unit-frontend', 'native:ubuntu-latest']) assert.ok(run.includes(job), job);
  assert.deepEqual(run.filter(job => /windows|macos|arm64|android|fast-partitions:rust|linux-regressions/.test(job)), []);
});

test('shared Rust code runs on every desktop platform and Android', () => {
  const run = names(plan(['src-tauri/src/pipeline/mod.rs']));
  assert.deepEqual(full.filter(job => !run.includes(job)).sort(), ['dependency-audits', 'fast-partitions:accessibility-state', 'fast-partitions:performance', 'fast-partitions:ui', 'frontend', 'linux-arm64']);
});

test('shared, unrecognized and missing file lists run everything', () => {
  for (const files of [
    ['package-lock.json'], ['package.json'], ['src-tauri/Cargo.lock'], ['src-tauri/Cargo.toml'], ['src-tauri/tauri.conf.json'], ['src-tauri/tauri.windows.conf.json'],
    ['src-tauri/build.rs'], ['src-tauri/build_support/speech.rs'], ['src-tauri/capabilities/default.json'], ['src-tauri/vendor/x/lib.rs'], ['.cargo/config.toml'],
    ['.github/workflows/pr-checks.yml'], ['.github/actions/session-backend/action.yml'], ['scripts/ci/pr-plan.mjs'], ['scripts/dev-session.mjs'], ['tests/OnePyFone.py'],
    ['something-new/file.txt'], ['README.md', 'something-new/file.txt'], [], null, undefined,
  ]) assert.deepEqual(names(plan(files)), full, JSON.stringify(files));
  assert.equal(full.length, switches.length + Object.values(matrices).flat().length);
});

test('a mixed change runs what each of its files needs', () => {
  const files = ['src/App.svelte', 'src-tauri/src/core/injection/windows.rs', 'docs/TESTING.md'];
  assert.deepEqual(new Set(names(plan(files))), new Set(files.flatMap(file => names(plan([file])))));
});

test('every file compiled into the Rust app runs Rust checks', () => {
  const missed = tracked.filter(isRustInput).filter(file => !names(plan([file])).some(job => /^(rust-partitions|fast-partitions:rust)/.test(job)));
  assert.deepEqual(missed, []);
});

test('processor-specific Rust code runs on ARM64', () => {
  const specific = tracked.filter(file => /^src-tauri\/src\/.*\.rs$/.test(file) && /target_arch|aarch64|arm64/.test(fs.readFileSync(path.join(root, file), 'utf8')));
  assert.ok(specific.length > 0);
  // The Android job builds for ARM64 itself.
  assert.deepEqual(specific.filter(file => !file.includes('/android/') && !areasOf(file).includes('macos-only Rust') && !plan([file]).run['linux-arm64']), []);
});

test('files treated as single-platform are compiled only there', () => {
  const allowed = {
    linux: ['#[cfg(target_os = "linux")]'],
    windows: ['#[cfg(windows)]', '#[cfg(target_os = "windows")]'],
    macos: ['#[cfg(target_os = "macos")]', '#[cfg(all(target_os = "macos", target_arch = "aarch64"))]'],
  };
  for (const [platform, files] of Object.entries(platformFiles)) for (const file of files) {
    const name = path.basename(file, '.rs');
    const directory = path.join(root, 'src-tauri/src', path.dirname(file));
    const parents = [path.join(directory, 'mod.rs'), `${directory}.rs`, path.join(directory, 'media_control.rs')].filter(parent => fs.existsSync(parent));
    const declarations = parents.flatMap(parent => {
      const lines = fs.readFileSync(parent, 'utf8').split('\n').map(line => line.trim());
      return lines.flatMap((line, index) => {
        const declared = new RegExp(`^(pub(\\([^)]*\\))? )?mod ${name};$`).test(line) || line === `#[path = "${name}.rs"]`;
        return declared ? [lines[index - 1]] : [];
      });
    });
    assert.equal(declarations.length, 1, `${file} must have exactly one module declaration`);
    assert.ok(allowed[platform].includes(declarations[0]), `${file} is declared with ${declarations[0]}`);
  }
});

test('the gate accepts a skip only when the plan chose it', () => {
  const docs = plan(['README.md']);
  const needs = (results, planned = docs, changes = 'success') => ({
    changes: { result: changes, outputs: { plan: JSON.stringify(planned) } },
    ...Object.fromEntries(Object.entries(results).map(([job, result]) => [job, { result, outputs: {} }])),
  });
  assert.deepEqual(gateProblems(needs({ android: 'skipped', 'rust-partitions': 'skipped', 'workflow-tests': 'success' })), []);
  for (const result of ['failure', 'cancelled']) assert.deepEqual(gateProblems(needs({ android: result })), [`android: ${result}`]);
  assert.deepEqual(gateProblems(needs({ android: 'skipped' }, plan(null))), ['android: skipped']);
  // Jobs that always run are not in the plan, so skipping one blocks.
  assert.deepEqual(gateProblems(needs({ 'blob-size-guard': 'skipped' })), ['blob-size-guard: skipped']);
  for (const result of ['failure', 'cancelled', 'skipped']) assert.deepEqual(gateProblems(needs({ android: 'skipped' }, docs, result)), [`changes: ${result}`]);
  assert.deepEqual(gateProblems({ changes: { result: 'success', outputs: {} }, android: { result: 'skipped' } }), ['changes: no readable plan']);
  assert.deepEqual(gateProblems({ android: { result: 'success' } }), ['changes: missing']);
});

test('each planned job reads its own entry and the gates cover all of them', () => {
  for (const job of [...switches, ...Object.keys(matrices)]) {
    assert.equal(jobs[job].if, `\${{ fromJSON(needs.changes.outputs.plan).run['${job}'] }}`, job);
    assert.ok([jobs[job].needs].flat().includes('changes'), job);
    if (matrices[job]) assert.equal(jobs[job].strategy.matrix.include, `\${{ fromJSON(needs.changes.outputs.plan).matrix['${job}'] }}`);
  }
  const gated = new Set(['required', 'rust', 'all-in-one-fast'].flatMap(job => jobs[job].needs));
  // The triage job was never required. A failed backend build skips its planned sessions, which blocks.
  assert.deepEqual([...switches, ...Object.keys(matrices)].filter(job => !gated.has(job)), ['triage-cli', 'session-backend']);
  assert.deepEqual(Object.keys(jobs).filter(job => !jobs[job].if).sort(), ['blob-size-guard', 'changes', 'workflow-tests']);
});
