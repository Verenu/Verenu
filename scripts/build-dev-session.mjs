#!/usr/bin/env node
// Builds the dev-session backend once so several session runners can share it.
// Start a session with VERENU_DEV_PREBUILT_BINARY set to the staged file.
import fs from 'node:fs/promises';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { root, rustFingerprint, sourceSnapshot } from './verification/identity.mjs';
import { syncBuildIdentityFile } from './verification/build-identity.mjs';
import { cargoTargetDirectory } from './verification/session.mjs';

const index = process.argv.indexOf('--out');
const out = index < 0 ? undefined : process.argv[index + 1];
if (!out || out.startsWith('--')) throw new Error('Expected --out DIRECTORY');

// A session checks this against the Rust files it finds when it starts.
const fingerprint = rustFingerprint(sourceSnapshot().files);
const identityFile = path.join(root, 'src-tauri', '.verenu-build-identity');
await syncBuildIdentityFile(identityFile, fingerprint);
const built = spawnSync('cargo', ['build', '--manifest-path', 'src-tauri/Cargo.toml', '--no-default-features', '--features', 'dev-session', '--bin', 'verenu'], {
  cwd: root,
  stdio: 'inherit',
  env: { ...process.env, VERENU_BUILD_FINGERPRINT: fingerprint, VERENU_BUILD_FINGERPRINT_FILE: identityFile },
});
if (built.error) throw built.error;
if (built.status !== 0) process.exit(built.status || 1);
if (rustFingerprint(sourceSnapshot().files) !== fingerprint) throw new Error('Rust source changed during the backend build');

const name = process.platform === 'win32' ? 'verenu.exe' : 'verenu';
await fs.mkdir(path.resolve(out), { recursive: true });
await fs.copyFile(path.join(cargoTargetDirectory(), 'debug', name), path.join(path.resolve(out), name));
console.log(`Built ${name} for Rust source ${fingerprint}`);
