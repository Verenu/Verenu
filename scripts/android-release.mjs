// Builds and signs the ARM64 APK that a release publishes. See "Android APKs" in docs/RELEASE.md.
//   node scripts/android-release.mjs build                 unsigned APK, no signing secrets needed
//   node scripts/android-release.mjs sign <directory>      Verenu_<version>_android_arm64-v8a.apk
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
// Tauri names build targets by Rust architecture and Android by ABI.
const TARGETS = { 'arm64-v8a': { target: 'aarch64', flavor: 'arm64' }, x86_64: { target: 'x86_64', flavor: 'x86_64' } };
const LIBRARIES = ['libverenu.so', 'libonnxruntime.so', 'libverenu_llama_server.so'];

export const apkName = (version, abi) => `Verenu_${version}_android_${abi}.apk`;

/**
 * Tauri's own formula. Every build of one version gets the same code, so Android accepts a nightly over a
 * nightly and the stable build over either. A counter would block a move to a stable build made earlier.
 */
export function versionCode(version) {
  const [major, minor, patch] = version.split('-')[0].split('.').map(Number);
  return major * 1_000_000 + minor * 1_000 + patch;
}

/** Problems that would stop phones from installing the APK or finding it. `badging` is aapt2's output. */
export function apkProblems(badging, files, { version, abi }) {
  const problems = [];
  const expect = (what, actual, wanted) => { if (actual !== wanted) problems.push(`${what} is ${actual}, expected ${wanted}`); };
  const [, name, code, versionName] = badging.match(/^package: name='([^']*)' versionCode='([^']*)' versionName='([^']*)'/m) ?? [];
  expect('package', name, 'com.verenu.app');
  expect('versionName', versionName, version);
  expect('versionCode', code, String(versionCode(version)));
  if (/^application-debuggable/m.test(badging)) problems.push('the APK is debuggable');
  const abis = [...new Set(files.flatMap(file => file.match(/^lib\/([^/]+)\//)?.[1] ?? []))];
  expect('ABIs', abis.join(' '), abi);
  for (const library of LIBRARIES) if (!files.includes(`lib/${abi}/${library}`)) problems.push(`${library} is missing`);
  return problems;
}

function buildTools() {
  const sdk = process.env.ANDROID_HOME || process.env.ANDROID_SDK_ROOT;
  if (!sdk) throw new Error('Set ANDROID_HOME to an installed Android SDK.');
  const versions = fs.readdirSync(path.join(sdk, 'build-tools')).filter(name => /^\d+\.\d+\.\d+$/.test(name))
    .sort((a, b) => b.localeCompare(a, undefined, { numeric: true }));
  if (!versions.length) throw new Error('Install Android build-tools.');
  return path.join(sdk, 'build-tools', versions[0]);
}

const run = (command, args, options = {}) => execFileSync(command, args, { cwd: root, stdio: 'inherit', ...options });
const read = (command, args) => execFileSync(command, args, { cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });

function build({ target }) {
  run('npm', ['run', 'build']);
  run('npm', ['run', 'android:sync']);
  run('npm', ['run', 'tauri', '--', 'android', 'build', '--apk', '--split-per-abi', '--target', target]);
}

function sign(abi, { flavor }, directory) {
  const { ANDROID_KEYSTORE_BASE64: keystore, ANDROID_KEYSTORE_PASSWORD: password, ANDROID_KEY_ALIAS: alias } = process.env;
  if (!keystore || !password || !alias) throw new Error('Set ANDROID_KEYSTORE_BASE64, ANDROID_KEYSTORE_PASSWORD and ANDROID_KEY_ALIAS.');
  const version = JSON.parse(fs.readFileSync(path.join(root, 'package.json'), 'utf8')).version;
  const tools = buildTools();
  const unsigned = path.join(root, `src-tauri/gen/android/app/build/outputs/apk/${flavor}/release/app-${flavor}-release-unsigned.apk`);
  const temporary = fs.mkdtempSync(path.join(os.tmpdir(), 'verenu-apk-'));
  try {
    const key = path.join(temporary, 'release.keystore');
    const aligned = path.join(temporary, 'aligned.apk');
    fs.writeFileSync(key, Buffer.from(keystore, 'base64'), { mode: 0o600 });
    run(path.join(tools, 'zipalign'), ['-P', '16', '4', unsigned, aligned]);
    fs.mkdirSync(directory, { recursive: true });
    const apk = path.join(directory, apkName(version, abi));
    run(path.join(tools, 'apksigner'), ['sign', '--ks', key, '--ks-key-alias', alias,
      '--ks-pass', 'env:ANDROID_KEYSTORE_PASSWORD', '--key-pass', 'env:ANDROID_KEYSTORE_PASSWORD',
      '--v4-signing-enabled', 'false', '--out', apk, aligned]);
    run(path.join(tools, 'apksigner'), ['verify', '--print-certs', apk]);
    run(path.join(tools, 'zipalign'), ['-c', '-P', '16', '4', apk]);
    const problems = apkProblems(read(path.join(tools, 'aapt2'), ['dump', 'badging', apk]), read('unzip', ['-Z1', apk]).split('\n'), { version, abi });
    if (problems.length) {
      fs.rmSync(apk);
      throw new Error(`The APK cannot be published: ${problems.join('; ')}`);
    }
    console.log(apk);
  } finally {
    fs.rmSync(temporary, { recursive: true, force: true });
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [step, directory] = process.argv.slice(2);
  // Emulators need x86_64. Releases use the default.
  const abi = process.env.VERENU_ANDROID_ABI || 'arm64-v8a';
  if (!TARGETS[abi]) throw new Error(`Unsupported ABI: ${abi}`);
  if (step === 'build') build(TARGETS[abi]);
  else if (step === 'sign' && directory) sign(abi, TARGETS[abi], path.resolve(directory));
  else throw new Error('Usage: android-release.mjs build | sign <directory>');
}
