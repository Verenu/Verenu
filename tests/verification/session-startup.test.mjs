import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { cargoDebugDirectoryStatus, cargoPackageNames, classifyPanicLocation, classifyPanicOsError, classifyStartupLog, createSessionDirectories, panicMessage, sessionIdentityMismatch, sessionStartupDiagnostics } from '../../scripts/verification/session.mjs';

test('backend identity comparison names stale source fields without exposing worktree paths', () => {
  const runner = { commit: 'runner-commit', fingerprint: 'a'.repeat(64), worktree: 'D:\\a\\Verenu\\Verenu' };
  assert.equal(sessionIdentityMismatch(runner, { ...runner }), null);

  const mismatch = sessionIdentityMismatch(runner, {
    commit: 'backend-commit', fingerprint: 'b'.repeat(64), worktree: 'D:\\a\\Verenu\\Verenu',
  });
  assert.deepEqual(mismatch, {
    fields: ['fingerprint'],
    runner: { commit: 'runner-commit', fingerprint: 'a'.repeat(64) },
    backend: { commit: 'backend-commit', fingerprint: 'b'.repeat(64) },
  });
  assert.equal(JSON.stringify(mismatch).includes('D:\\a\\'), false);
});

test('a binary compiled from other Rust sources is stale even when the launcher fingerprint matches', () => {
  const runner = { commit: 'c', fingerprint: 'a'.repeat(64), buildFingerprint: 'b'.repeat(64), worktree: '/w' };
  assert.equal(sessionIdentityMismatch(runner, { ...runner }), null);
  assert.deepEqual(sessionIdentityMismatch(runner, { ...runner, buildFingerprint: 'c'.repeat(64) }).fields, ['buildFingerprint']);
  assert.deepEqual(sessionIdentityMismatch(runner, { ...runner, buildFingerprint: undefined }).fields, ['buildFingerprint']);
});

test('panic location includes only allowlisted sources and numeric lines', () => {
  const packages = cargoPackageNames('[[package]]\r\nname = "tauri"\r\nversion = "2.8.0"\r\n');
  assert.deepEqual(classifyPanicLocation("thread 'main' (1) panicked at C:\\private\\tauri-2.8.0\\src\\lib.rs:135:9:\nprivate panic", packages), { source: 'tauri', line: 135 });
  assert.equal(classifyPanicLocation("thread 'main' panicked at C:\\private\\secret-1.0.0\\src\\lib.rs:135:9:\nprivate", packages), null);
  assert.deepEqual(classifyPanicLocation("thread 'main' panicked at src/dev_session.rs:35:5:\nprivate"), { source: 'dev-session', line: 35 });
  assert.deepEqual(classifyPanicLocation("thread 'main' panicked at src/data/db/schema.rs:42:5:\nprivate"), { source: 'app-source', line: 42 });
  assert.equal(classifyPanicLocation("thread 'main' panicked at C:\\private\\secret.rs:20:5:\nprivate"), null);
  assert.equal(classifyPanicLocation('error: source example tauri-2.8.0/src/lib.rs:135:9'), null);
});

test('a failed start shows the words of the app without private paths or keys', () => {
  const log = (message) => `Running target/debug/verenu\n\n\u001b[1mthread 'main' (12) panicked at /home/someone/tauri-2.8.0/src/app.rs:1425:11:\u001b[0m\n${message}\nnote: run with \`RUST_BACKTRACE=1\`\nlater output`;
  assert.equal(panicMessage(log('Failed to setup app: Agent profile directory is not private to this user')),
    'Failed to setup app: Agent profile directory is not private to this user');
  assert.equal(panicMessage(log('Cannot open /home/someone/data'), '/home/someone'), 'Cannot open ~/data');
  assert.equal(panicMessage(log(`Bad key sk-${'a1'.repeat(20)} here`)), 'Bad key [hidden] here');
  assert.equal(panicMessage(log('x '.repeat(600))).length, 500);
  assert.equal(panicMessage('error: private output without a panic'), null);
});

test('session folders are writable only by their owner under any umask', { skip: process.platform === 'win32' }, async () => {
  const parent = await fs.mkdtemp(path.join(os.tmpdir(), 'verenu-session-folders-'));
  const previous = process.umask();
  try {
    for (const umask of [0o000, 0o002, 0o022, 0o077]) {
      process.umask(umask);
      const stateRoot = path.join(parent, `umask-${umask.toString(8)}`);
      const directory = path.join(stateRoot, 'session');
      // A folder left by an earlier session is corrected too.
      await fs.mkdir(path.join(directory, 'data'), { recursive: true });
      for (const session of [directory, path.join(stateRoot, 'new-session')]) {
        await createSessionDirectories(stateRoot, session);
        for (const folder of [stateRoot, session, path.join(session, 'data')]) {
          assert.equal((await fs.stat(folder)).mode & 0o777, 0o700, `${path.relative(parent, folder)} under umask ${umask.toString(8)}`);
        }
      }
    }
  } finally {
    process.umask(previous);
    await fs.rm(parent, { recursive: true, force: true });
  }
});

test('panic OS error classification retains only the numeric code', () => {
  assert.equal(classifyPanicOsError("thread 'main' panicked at private.rs:42:5:\r\ncalled `Result::unwrap()` on an `Err` value: Os { code: 5, kind: PermissionDenied, message: \"private\" }"), 5);
  assert.equal(classifyPanicOsError('compiler output Os { code: 5, kind: PermissionDenied }'), null);
  assert.equal(classifyPanicOsError("thread 'main' panicked at private.rs:42:5:\nOs { code: 99999, kind: Other }"), null);
});

test('cargo directory diagnostics report existence without exposing paths', async () => {
  const target = await fs.mkdtemp(path.join(os.tmpdir(), 'verenu-startup-test-'));
  try {
    await fs.mkdir(path.join(target, 'debug', 'deps'), { recursive: true });
    assert.deepEqual(await cargoDebugDirectoryStatus(target), { profile: true, examples: false, deps: true });
    assert.deepEqual(await cargoDebugDirectoryStatus(target, async () => { throw Object.assign(new Error('private'), { code: 'EACCES' }); }), { profile: null, examples: null, deps: null });
  } finally {
    await fs.rm(target, { recursive: true, force: true });
  }
});

test('backend identity mismatch can include repo-relative digests without source contents', () => {
  const runner = { commit: 'runner-commit', fingerprint: 'a'.repeat(64), worktree: 'D:\\a\\Verenu\\Verenu' };
  const sourceChanges = {
    count: 1,
    files: [{ path: 'src/generated.rs', before: null, after: { state: 'present', mode: '33188', type: 'file', sha256: 'c'.repeat(64) } }],
    truncated: false,
  };
  const mismatch = sessionIdentityMismatch(runner, {
    ...runner, fingerprint: 'b'.repeat(64),
  }, sourceChanges);
  assert.deepEqual(mismatch.sourceChanges, sourceChanges);
  assert.equal(JSON.stringify(mismatch).includes('D:\\a\\'), false);
  assert.equal(JSON.stringify(mismatch).includes('source contents'), false);
});

test('startup diagnostics expose safe child exit details without log contents', () => {
  const diagnostics = sessionStartupDiagnostics({
    launcherPid: 42,
    status: 'stopped',
    childFailure: {
      component: 'tauri',
      kind: 'unexpected-exit',
      exitCode: 1,
      signal: null,
      message: 'SYNTHETIC_PRIVATE_STARTUP_LOG',
    },
  }, 42, { exitCode: 1, errorCode: 'not-a-safe-code' });

  assert.deepEqual(diagnostics, {
    manifestState: 'stopped',
    failedComponent: 'tauri',
    failureKind: 'unexpected-exit',
    childExitCode: 1,
    launcherExitCode: 1,
  });
  assert.equal(JSON.stringify(diagnostics).includes('SYNTHETIC_PRIVATE_STARTUP_LOG'), false);
});

test('startup diagnostics ignore manifests owned by another process', () => {
  assert.deepEqual(sessionStartupDiagnostics({
    launcherPid: 7,
    status: 'stopped',
    childFailure: { component: 'tauri', kind: 'unexpected-exit', exitCode: 1 },
  }, 42), { manifestState: 'missing' });
});

test('startup log classification exposes only fixed categories, never raw text', () => {
  const log = '\u001b[31merror[E0308]:\u001b[0m private path and value\nerror: linking with private-linker failed\nthread private-name panicked at private-file\nNo space left on device\n';
  assert.deepEqual(classifyStartupLog(log), ['rust-compiler-error', 'linker-error', 'disk-full', 'runtime-panic']);
  assert.deepEqual(classifyStartupLog('error: failed to run custom build command for private-package\nerror: failed to get private-dependency'), ['build-script-error', 'dependency-error']);
  assert.deepEqual(classifyStartupLog('private transcript and token'), []);
  assert.deepEqual(classifyStartupLog("thread 'main' panicked at private-file:\nfailed to prepare isolated dev session: private details"), ['runtime-panic', 'dev-session-prepare-panic']);
  assert.deepEqual(classifyStartupLog("thread 'main' panicked at private-file:\nerror building Verenu: private details"), ['runtime-panic', 'app-build-panic']);
  assert.deepEqual(classifyStartupLog('error[E0308]: compiler error\n  .expect("error building Verenu")'), ['rust-compiler-error']);
  assert.deepEqual(classifyStartupLog("thread 'main' panicked at private-file: error building Verenu: private details"), ['runtime-panic', 'app-build-panic']);
  assert.equal(JSON.stringify(classifyStartupLog(log)).includes('private'), false);
});
