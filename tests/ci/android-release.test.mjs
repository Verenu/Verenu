import assert from 'node:assert/strict';
import fs from 'node:fs';
import test from 'node:test';
import YAML from 'yaml';
import { apkName, apkProblems, versionCode } from '../../scripts/android-release.mjs';

const workflow = name => YAML.parse(fs.readFileSync(new URL(`../../.github/workflows/${name}`, import.meta.url), 'utf8'));
const nightly = workflow('morning-release.yml');

const version = '0.21.0-nightly.20261228.1';
const badging = (overrides = {}) => {
  const values = { name: 'com.verenu.app', code: '21000', versionName: version, extra: '', ...overrides };
  return `package: name='${values.name}' versionCode='${values.code}' versionName='${values.versionName}' platformBuildVersionName='16'\n${values.extra}`;
};
const files = ['AndroidManifest.xml', 'lib/arm64-v8a/libverenu.so', 'lib/arm64-v8a/libonnxruntime.so', 'lib/arm64-v8a/libverenu_llama_server.so'];
const problems = (text, list = files) => apkProblems(text, list, { version, abi: 'arm64-v8a' });

test('the version code lets a nightly become the stable build of the same version', () => {
  assert.equal(versionCode('0.21.0'), versionCode(version));
  assert.ok(versionCode('0.22.0-nightly.20270101') > versionCode('0.21.9'));
  assert.ok(versionCode('1.0.0') > versionCode('0.999.999'));
});

test('an APK that phones could not install or run is refused', () => {
  assert.deepEqual(problems(badging()), []);
  for (const [text, list, message] of [
    [badging({ name: 'com.verenu.app.debug' }), files, /package/],
    [badging({ versionName: '0.21.0' }), files, /versionName/],
    [badging({ code: '1' }), files, /versionCode/],
    [badging({ extra: 'application-debuggable\n' }), files, /debuggable/],
    [badging(), [...files, 'lib/x86_64/libverenu.so'], /ABIs/],
    [badging(), files.slice(0, 3), /llama_server/],
  ]) assert.match(problems(text, list).join('; '), message);
});

test('the nightly publishes the name the updater looks for', () => {
  assert.equal(apkName('${RELEASE_VERSION}', 'arm64-v8a'), 'Verenu_${RELEASE_VERSION}_android_arm64-v8a.apk');
  const hash = nightly.jobs.publish.steps.find(step => step.name === 'Verify and hash release assets');
  assert.ok(hash.run.includes(apkName('${RELEASE_VERSION}', 'arm64-v8a')));
  assert.ok(nightly.jobs.publish.needs.includes('android'));
});

test('only the signing step can read the Android key', () => {
  const steps = Object.values(nightly.jobs).flatMap(job => job.steps ?? []);
  const readers = steps.filter(step => /secrets\.ANDROID_[A-Z0-9_]+ *}}/.test(JSON.stringify(step)));
  assert.deepEqual(readers.map(step => step.name), ['Sign, check and name APK']);
});

test('neither a missing key nor a failed Android build blocks the desktop nightly', () => {
  const condition = nightly.jobs.publish.if.replace(/^\$\{\{|\}\}$/g, '').replaceAll('arch-package', 'arch');
  const publishes = (android, key, desktop = {}) => new Function('needs', 'cancelled', `return ${condition}`)({
    prepare: { outputs: { should_release: 'true', android: key } },
    build: { result: 'success' }, verify: { result: 'success' }, arch: { result: 'success' }, ...desktop, android: { result: android },
  }, () => false);
  assert.equal(publishes('skipped', 'false'), true);
  assert.equal(publishes('success', 'true'), true);
  assert.equal(publishes('failure', 'true'), true);
  assert.equal(publishes('cancelled', 'true'), true);
  for (const job of ['build', 'verify', 'arch']) for (const result of ['failure', 'cancelled']) assert.equal(publishes('success', 'true', { [job]: { result } }), false, `${job}: ${result}`);
  assert.ok(!nightly.jobs['arch-package'].needs.includes('android'));
});
