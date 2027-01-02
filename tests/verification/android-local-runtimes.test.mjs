import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import test from 'node:test';
import { LLAMA_ANDROID_BINARY } from '../../scripts/android-local-runtimes.mjs';

test('Cargo launched by Tauri from the repository root uses Android 16 KB linker flags', () => {
  const rootConfig = readFileSync(new URL('../../.cargo/config.toml', import.meta.url), 'utf8');
  const crateConfig = new URL('../../src-tauri/.cargo/config.toml', import.meta.url);
  for (const target of ['aarch64-linux-android', 'x86_64-linux-android']) {
    const targetConfig = rootConfig.split(`[target.${target}]`)[1]?.split('\n[target.')[0] ?? '';
    assert.match(targetConfig, /link-arg=-Wl,-z,max-page-size=16384/);
    assert.match(targetConfig, /link-arg=-Wl,-z,common-page-size=16384/);
    assert.match(targetConfig, /link-arg=-Wl,--no-undefined/);
    assert.doesNotMatch(targetConfig, /c\+\+_shared|--no-as-needed/);
  }
  assert.equal(existsSync(crateConfig), false, 'Cargo config must be discoverable from the Tauri CLI repository-root working directory');
});

test('packaged executable name matches the native resolver', () => {
  const source = readFileSync(new URL('../../src-tauri/src/android/local_ai.rs', import.meta.url), 'utf8');
  assert.ok(source.includes(`pub const LLAMA_BINARY: &str = "${LLAMA_ANDROID_BINARY}";`));
});

test('Android fixture IPC is opt-in and prohibited in release builds', () => {
  const build = readFileSync(new URL('../../src-tauri/build.rs', import.meta.url), 'utf8');
  assert.match(build, /CARGO_FEATURE_ANDROID_LOCAL_TESTING/);
  assert.match(build, /PROFILE.*release/);
  const source = readFileSync(new URL('../../src-tauri/src/lib.rs', import.meta.url), 'utf8');
  assert.match(source, /#\[cfg\(all\(debug_assertions, feature = "android-local-testing", target_os = "android"\)\)\]\s+commands::android_test_local_audio/);
});
