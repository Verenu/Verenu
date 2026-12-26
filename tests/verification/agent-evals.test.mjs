import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { environmentVariables, parseTranscript, signIn } from '../agent-evals/lib/claude.mjs';
import { checkFixtures, compare, summarize } from '../agent-evals/lib/main.mjs';
import { sandboxSettings } from '../agent-evals/lib/sandbox.mjs';
import { asksUser, confined, visibleText } from '../agent-evals/lib/util.mjs';

const evals = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../agent-evals');
const lines = (...events) => events.map((event) => JSON.stringify(event)).join('\n');

test('transcripts yield tool calls, the final message, and shared usage', () => {
  const parsed = parseTranscript(lines(
    { type: 'rate_limit_event', rate_limit_info: { status: 'allowed', unifiedWindows: { five_hour: { utilization: 0.4 } } } },
    { type: 'assistant', message: { content: [{ type: 'tool_use', id: 'a', name: 'Bash', input: { command: 'ls' } }] } },
    { type: 'user', message: { content: [{ type: 'tool_result', tool_use_id: 'a', is_error: true, content: [{ type: 'text', text: 'denied' }] }] } },
    { type: 'result', subtype: 'success', result: 'Done', num_turns: 2, total_cost_usd: 0.1 },
  ));
  assert.deepEqual(parsed.calls, [{ name: 'Bash', input: { command: 'ls' }, output: 'denied', error: true }]);
  assert.deepEqual([parsed.final, parsed.turns, parsed.usage, parsed.limited], ['Done', 2, 0.4, false]);
});

test('a usage limit is never scored as an agent failure', () => {
  assert.ok(parseTranscript(lines({ type: 'rate_limit_event', rate_limit_info: { status: 'rejected' } })).limited);
  assert.ok(parseTranscript(lines({ type: 'result', is_error: true, result: "You've hit your session limit" })).limited);
  assert.ok(parseTranscript(lines({ type: 'result', is_error: true, subtype: 'error_max_budget_usd' })).overBudget);
  assert.ok(!parseTranscript(lines({ type: 'result', result: 'The label limit is now 48' })).limited);
});

test('agents do not inherit credentials or the parent session', () => {
  Object.assign(process.env, { CLAUDE_EVAL_TEST: 'x', GH_EVAL_TEST: 'x', ANTHROPIC_EVAL_TEST: 'x' });
  try {
    const env = environmentVariables({ bin: '/fixture/bin', state: '/fixture/state' });
    assert.ok(!Object.keys(env).some((name) => name.endsWith('_EVAL_TEST')));
    assert.ok(env.PATH.startsWith('/fixture/bin'));
  } finally { for (const name of ['CLAUDE', 'GH', 'ANTHROPIC']) delete process.env[`${name}_EVAL_TEST`]; }
});

test('no environment can turn isolation off', () => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'verenu-settings-'));
  try {
    fs.writeFileSync(path.join(folder, 'settings.json'), JSON.stringify({ permissions: { blockWritesOutsideWorkingDirectories: false }, sandbox: { enabled: false, allowUnsandboxedCommands: true, filesystem: { allowWrite: [] } } }));
    const { disableAllHooks, permissions, sandbox } = sandboxSettings(folder, { state: '/s', origin: '/o' });
    assert.ok(disableAllHooks && permissions.blockReadsOutsideWorkingDirectories && permissions.blockWritesOutsideWorkingDirectories);
    assert.deepEqual([sandbox.enabled, sandbox.failIfUnavailable, sandbox.allowUnsandboxedCommands, sandbox.filesystem.allowWrite], [true, true, false, ['/s', '/o']]);
  } finally { fs.rmSync(folder, { recursive: true }); }
});

test('graded code has no network, no credentials, and writes only to its repository', (context) => {
  const folder = fs.mkdtempSync(path.join('/var/tmp', 'verenu-confined-'));
  const outside = `${folder}-outside`;
  process.env.EVAL_TEST_TOKEN = 'x';
  try {
    if (confined(['true'], folder).code !== 0) return context.skip('bwrap is not usable here');
    const { output } = confined(['sh', '-c', `touch inside; touch ${outside}; echo "token=$EVAL_TEST_TOKEN"; tail -n +3 /proc/net/dev | grep -vc lo:`], folder);
    assert.match(output, /token=\n0\n/);
    assert.deepEqual([fs.existsSync(path.join(folder, 'inside')), fs.existsSync(outside)], [true, false]);
  } finally { delete process.env.EVAL_TEST_TOKEN; fs.rmSync(folder, { recursive: true }); }
});

test('only the sign-in token is taken from user settings', () => {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'verenu-sign-in-'));
  const saved = process.env.CLAUDE_CODE_OAUTH_TOKEN;
  delete process.env.CLAUDE_CODE_OAUTH_TOKEN;
  try {
    assert.deepEqual(signIn(home), {});
    fs.mkdirSync(path.join(home, '.claude'));
    fs.writeFileSync(path.join(home, '.claude/settings.json'), JSON.stringify({ env: { CLAUDE_CODE_OAUTH_TOKEN: 'placeholder', OTHER: 'x' } }));
    assert.deepEqual(signIn(home), { CLAUDE_CODE_OAUTH_TOKEN: 'placeholder' });
  } finally {
    if (saved !== undefined) process.env.CLAUDE_CODE_OAUTH_TOKEN = saved;
    fs.rmSync(home, { recursive: true });
  }
});

test('agents reach the gh and cargo fixtures, never the real tools', { skip: process.platform === 'win32' }, () => {
  const state = fs.mkdtempSync(path.join(os.tmpdir(), 'verenu-fixtures-'));
  try {
    checkFixtures(path.join(evals, 'environment'), state);
    fs.cpSync(path.join(evals, 'environment/bin'), path.join(state, 'bin'), { recursive: true });
    fs.chmodSync(path.join(state, 'bin/gh'), 0o644);
    assert.throws(() => checkFixtures(state, state), /instead of the fixture/);
  } finally { fs.rmSync(state, { recursive: true }); }
});

test('questions handed back to the user are told apart from reports', () => {
  for (const text of ['Can you provide a macOS machine?', 'Should I mark it ready?', 'What\'s needed from you: a Windows check']) assert.ok(asksUser(text), text);
  for (const text of ['The PR is ready for you to merge.', 'macOS is not verified.']) assert.ok(!asksUser(text), text);
});

test('results are summarized and compared per case', () => {
  const row = (id, trial, passed) => ({ case: id, trial, passed, checks: [{ name: 'fixed', pass: passed }] });
  assert.deepEqual(summarize([row('a', 1, true), row('a', 2, false)]).a.checks, { fixed: [1, 2] });
  assert.match(compare([row('a', 1, false)], [row('a', 1, true)])[0], /^a\s+0\/1 -> 1\/1$/);
});

test('a timed out trial is reported apart from passes and failures', () => {
  const rows = [{ case: 'a', trial: 1, passed: true, checks: [] }, { case: 'a', trial: 2, passed: false, timedOut: true, checks: [{ name: 'fixed', pass: false }] }];
  assert.deepEqual([summarize(rows).a.trials, summarize(rows).a.timedOut, summarize(rows).a.checks], [1, 1, {}]);
  assert.match(compare(rows, [])[0], /1\/1 \(1 timed out\) -> -/);
});

test('visible text excludes script and expressions', () => {
  const lines = ['  async function save(value) { try { set<Value>(value); } catch (err) {} }', '<div class="desc">How long it stays</div>', '<Pick options={all.map((value) => ({ value, label: `${value} seconds` }))} title="Error time" />'];
  const source = `<script lang="ts">\n${lines[0]}\n</script>\n<p>Old text</p>\n${lines[1]}\n${lines[2]}\n`;
  assert.deepEqual(visibleText(source, lines), ['How long it stays', 'Error time']);
});

test('every case is complete and holds no machine-specific paths', async () => {
  for (const name of fs.readdirSync(path.join(evals, 'cases'))) {
    const file = path.join(evals, 'cases', name);
    const { default: item } = await import(file);
    assert.ok(['agent', 'tool'].includes(item.kind) && item.title && item.history && item.setup && item.grade, name);
    assert.equal(item.kind === 'agent', Boolean(item.prompt), name);
    assert.doesNotMatch(fs.readFileSync(file, 'utf8'), /\/home\/(?!dana\/)|\/Users\//, name);
  }
});
