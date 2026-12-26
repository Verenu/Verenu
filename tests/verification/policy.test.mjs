import test from 'node:test';
import assert from 'node:assert/strict';
import { requirements, nativeRequirements, evaluate, incompleteUnlessFailed, nextSteps, observedRecords } from '../../scripts/verification/policy.mjs';
const identity = { fingerprint: 'current', worktree: '/owned' };
const passed = { category: 'session', status: 'passed', ...identity };
test('backend setting writes require Rust and real session checks', () => {
  assert.ok(requirements(['src-tauri/src/commands/settings.rs']).includes('session'));
  assert.ok(requirements(['src-tauri/src/commands/settings.rs']).includes('rust'));
});
test('native source cannot be verified by renderer checks', () => {
  assert.ok(requirements(['src-tauri/src/core/hotkey/linux.rs']).includes('native'));
  assert.equal(evaluate(['native'], [{ ...passed, category: 'renderer' }], identity).status, 'incomplete');
});
test('missing, skipped, stale, foreign and flaky evidence is incomplete', () => {
  for (const records of [[], [{ ...passed, status: 'skipped' }], [{ ...passed, fingerprint: 'old' }], [{ ...passed, worktree: '/other' }], [{ ...passed, flaky: true }]]) {
    assert.equal(evaluate(['session'], records, identity).status, 'incomplete');
  }
});
test('any task-required failure defeats later passing evidence', () => {
  assert.equal(evaluate(['session'], [{ ...passed, status: 'failed' }, passed], identity).status, 'failed');
});
test('acceptance evidence needs an observed outcome bound to current code', () => {
  const criteria = [{ id: 'saved', expected: 'Context survives restart' }];
  assert.equal(evaluate(['session'], [passed], identity, criteria).status, 'incomplete');
  const outcome = { ...passed, category: 'acceptance', criterion: 'saved', observed: 'Context remained after restart', artifacts: [{ path: '/evidence', sha256: 'hash' }] };
  assert.equal(evaluate(['session'], [passed, { ...outcome, artifacts: [] }], identity, criteria).status, 'incomplete');
  assert.equal(evaluate(['session'], [passed, outcome], identity, criteria).status, 'verified');
  assert.equal(evaluate(['session'], [passed, outcome, { ...outcome, status: 'failed' }], identity, criteria).status, 'failed');
});
test('requirements can only be extended and unknown categories are rejected', () => {
  assert.ok(requirements(['src/App.svelte'], ['native']).includes('inspection'));
  assert.ok(requirements(['src/App.svelte'], ['native']).includes('native'));
  assert.throws(() => requirements([], ['made-up']));
});
test('incomplete outcomes never downgrade a failed verification', () => {
  assert.equal(incompleteUnlessFailed('failed'), 'failed');
  assert.equal(incompleteUnlessFailed('verified'), 'incomplete');
  assert.equal(incompleteUnlessFailed('incomplete'), 'incomplete');
});

test('CI, HTML, native pill and Android edits select their relevant checks', () => {
  for (const [file, expected] of [
    ['.github/workflows/pr-checks.yml', ['ci', 'unit']],
    ['pill.html', ['renderer', 'session', 'inspection', 'native']],
    ['src-tauri/src/pipeline/pill.rs', ['rust', 'pipeline', 'native']],
    ['src-tauri/android/kotlin/com/verenu/app/VerenuBridge.kt', ['android']],
    ['tests/browser/session.spec.mjs', ['session']],
  ]) for (const category of expected) assert.ok(requirements([file]).includes(category), `${file}: ${category}`);
});

test('native evidence cannot substitute another platform or capability', () => {
  const native = nativeRequirements(['src-tauri/src/core/injection/linux.rs']);
  assert.deepEqual(native, ['insertion', 'clipboard', 'focus'].map(scope => ({ platform: 'linux', scope })));
  const row = { ...passed, category: 'native-integration', platform: 'linux', scope: ['focused-text'] };
  assert.equal(evaluate(['native-integration'], [row], identity, [], native).status, 'incomplete');
  assert.equal(evaluate(['native-integration'], [{ ...row, platform: 'darwin', scope: ['insertion', 'clipboard', 'focus'] }], identity, [], native).status, 'incomplete');
  assert.equal(evaluate(['native-integration'], [{ ...row, scope: ['insertion', 'clipboard', 'focus'] }], identity, [], native).status, 'verified');
  assert.equal(evaluate(['native-integration'], [{ ...passed, category: 'native-integration' }], identity).status, 'incomplete');
  assert.throws(() => nativeRequirements([], [{ platform: 'unknown', scope: 'clipboard' }]));
});

test('skill setup documentation does not require native permission checks', () => {
  assert.deepEqual(nativeRequirements(['Agent-Skills/verenu-control/setup/SKILL.md']), []);
  assert.deepEqual(nativeRequirements(['src/lib/views/Setup.svelte']),
    ['linux', 'darwin', 'win32'].map(platform => ({ platform, scope: 'permissions' })));
});

test('flaky or skipped acceptance cannot be erased by a later passing record', () => {
  const row = { ...passed, category: 'acceptance', criterion: 'saved', observed: 'Saved', artifacts: [{ path: '/evidence' }] };
  for (const invalid of [{ ...row, flaky: true }, { ...row, status: 'skipped' }]) {
    assert.equal(evaluate([], [invalid, row], identity, [{ id: 'saved', expected: 'Saved' }]).status, 'incomplete');
  }
});

test('platforms this machine cannot run stay incomplete and are named for the handoff', () => {
  const native = nativeRequirements(['src-tauri/src/app_hotkey.rs']);
  const linux = { ...passed, category: 'native-integration', platform: 'linux', scope: ['shortcuts'] };
  const outcome = evaluate(['native-integration'], [linux], identity, [], native);
  assert.equal(outcome.status, 'incomplete');
  const [step] = nextSteps(outcome.issues, 'linux');
  assert.match(step, /darwin shortcuts, win32 shortcuts/);
  assert.match(step, /ready for review/);
});

test('a gap this machine can close is never described as ready to hand off', () => {
  const native = nativeRequirements(['src-tauri/src/app_hotkey.rs']);
  const { issues } = evaluate(['rust', 'native-integration'], [{ ...passed, category: 'native-integration', platform: 'linux', scope: ['shortcuts'] }], identity, [], native);
  assert.ok(nextSteps(issues, 'linux').every((step) => !/ready for review/.test(step)));
});

test('next steps cover missing checks and never offer a new pass to clear a recorded failure', () => {
  const criteria = [{ id: 'saved', expected: 'Saved' }, { id: 'shown', expected: 'Shown' }];
  const failed = { ...passed, category: 'acceptance', criterion: 'saved', status: 'failed' };
  const steps = nextSteps(evaluate(['static', 'unit'], [failed], identity, criteria).issues, 'linux');
  assert.equal(steps.length, 3);
  assert.match(steps[0], /static, unit/);
  assert.match(steps[1], /^Resolve .* saved/);
  assert.match(steps[2], /^Record shown: if it passed, --observed/);
});

test('a missing native check does not hide that only other platforms are left', () => {
  const windows = evaluate(['native-integration'], [], identity, [], [{ platform: 'win32', scope: 'shortcuts' }]);
  assert.equal(windows.status, 'incomplete');
  assert.match(nextSteps(windows.issues, 'linux').join('\n'), /^Needs another platform: win32 shortcuts.*ready for review/);
  const unsupported = evaluate(['native-integration'], [{ ...passed, category: 'native-integration', status: 'incomplete', unsupported: true, platform: 'darwin', scope: ['focused-text'] }], identity, [], [{ platform: 'win32', scope: 'shortcuts' }]);
  assert.equal(unsupported.status, 'incomplete');
  assert.match(nextSteps(unsupported.issues, 'darwin').join('\n'), /^Needs another platform: win32 shortcuts.*ready for review/);
  const both = evaluate(['native-integration', 'inspection'], [], identity, [], [{ platform: 'win32', scope: 'shortcuts' }, { platform: 'linux', scope: 'shortcuts' }]);
  const steps = nextSteps(both.issues, 'linux');
  assert.match(steps[0], /^Record inspection: look/);
  assert.match(steps[1], /^Record linux shortcuts: test it on this machine.*--evidence/);
  assert.doesNotMatch(steps[2], /ready for review/);
});

test('an unusable native record still blocks the handoff', () => {
  const linux = { ...passed, category: 'native-integration', platform: 'linux', scope: ['focused-text'] };
  for (const problem of [{ fingerprint: 'old' }, { flaky: true }, { status: 'incomplete', reason: 'Fixture was not ready in time' }]) {
    const { issues } = evaluate(['native-integration'], [{ ...linux, ...problem }], identity, [], [{ platform: 'win32', scope: 'shortcuts' }]);
    const steps = nextSteps(issues, 'linux').join('\n');
    assert.match(steps, /^Resolve native-integration/);
    assert.doesNotMatch(steps, /ready for review/);
  }
});

test('only Linux is told to run the native fixture', () => {
  const { issues } = evaluate(['rust', 'native-integration'], [], identity);
  assert.match(nextSteps(issues, 'linux').join('\n'), /^Record rust, native-integration: run verify:task/);
  const mac = nextSteps(issues, 'darwin');
  assert.equal(mac.length, 2);
  assert.match(mac[0], /^Record native-integration: its automatic fixture needs Linux.*--evidence/);
  assert.match(mac[1], /^Record rust: run verify:task/);
});

test('evidence that is present but unusable gets a next step', () => {
  const { issues } = evaluate(['session'], [{ ...passed, status: 'incomplete', reason: 'Session partition coverage is missing or duplicated' }], identity);
  assert.match(nextSteps(issues, 'linux').join('\n'), /^Resolve session: Session partition coverage.*complete current records/);
  const stale = evaluate(['inspection'], [{ ...passed, category: 'inspection', fingerprint: 'old' }], identity);
  const steps = nextSteps(stale.issues, 'linux');
  assert.equal(steps.length, 1);
  assert.match(steps[0], /^Record inspection: look at the changed UI/);
});

test('observed outcomes become acceptance evidence bound to current source', () => {
  const criteria = [{ id: 'saved', expected: 'Context survives restart' }];
  const describe = (path) => ({ path, sha256: 'hash' });
  const records = observedRecords(['--observed', 'saved=Name = same after restart', '--artifact', 'a.png', '--artifact', 'b.png'], criteria, identity, describe);
  assert.equal(records[0].observed, 'Name = same after restart');
  assert.equal(records[0].artifacts.length, 2);
  assert.equal(evaluate(['session'], [passed, ...records], identity, criteria).status, 'verified');
  for (const args of [['--observed', 'saved=seen'], ['--observed', 'saved'], ['--observed', 'saved= ', '--artifact', 'a'], ['--observed', 'other=seen', '--artifact', 'a'], ['--artifact', 'a']]) {
    assert.throws(() => observedRecords(args, criteria, identity, describe));
  }
});
