import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { archiveCases, assertOutsideRepository, fixtureCases } from '../../scripts/prompt-benchmark/cases.mjs';
import { score } from '../../scripts/prompt-benchmark/score.mjs';
import { answersText, compare, comparisonText, scoreTable, summarize } from '../../scripts/prompt-benchmark/report.mjs';

const cases = ['a', 'b'].map((id) => ({ id, categories: ['list'], spoken: 'ask Priya on Tuesday', alternate: null, expected: 'Ask Priya on Tuesday.', profile: 'casual', intensity: 'light' }));
const answer = (id, prompt, run, output, extra = {}) => ({ case: id, prompt, model: 'groq/x', run, output, error: output === null ? 'HTTP 500' : null, latency_ms: 100 * run, input_tokens: 10, output_tokens: 5, ...extra });
const good = 'Ask Priya on Tuesday.';
const bad = 'Ask on Tuesday.';

test('repeats are averaged, flips counted, and errors kept out of quality', () => {
  const [group] = summarize(cases, [answer('a', 'old', 1, good), answer('a', 'old', 2, bad), answer('b', 'old', 1, good), answer('b', 'old', 2, null)], () => 0.001);
  assert.equal(group.totals.pass_rate, 0.75);
  assert.equal(group.totals.unstable, 1);
  assert.equal(group.totals.errors, 1);
  assert.equal(group.totals.p95_ms, 200);
  assert.equal(group.totals.cost_per_1000.toFixed(3), '1.000');
  assert.equal(group.per_case[1].meaning, 1);
});

test('an unknown price is never shown as free', () => {
  const [group] = summarize(cases, [answer('a', 'old', 1, good)], () => null);
  assert.equal(group.totals.cost_per_1000, null);
  assert.match(scoreTable([group]), /unknown/);
  assert.equal(group.totals.unanswered_cases, 1);
});

test('a comparison names what got worse even when the average improves', () => {
  const groups = summarize(cases, [answer('a', 'old', 1, good), answer('b', 'old', 1, 'Nope nothing here'), answer('a', 'new', 1, bad), answer('b', 'new', 1, good)], () => 0);
  const result = compare(groups[0], groups[1]);
  assert.ok(result.metrics.meaning.after > result.metrics.meaning.before);
  assert.deepEqual([result.worse.map((entry) => entry.id), result.better.map((entry) => entry.id)], [['a'], ['b']]);
  assert.match(comparisonText(result), /Got worse \(1\)/);
  assert.match(answersText(cases, groups), /missing: Priya/);
});

test('cases one side never answered are left out of the comparison', () => {
  const groups = summarize(cases, [answer('a', 'old', 1, good), answer('b', 'old', 1, good), answer('a', 'new', 1, good), answer('b', 'new', 1, null)], () => 0);
  assert.equal(compare(groups[0], groups[1]).cases, 1);
});

test('the archive is read without changes and unusable labels say why', () => {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'verenu-benchmark-test-'));
  try {
    const file = path.join(directory, 'archive.db');
    const db = new DatabaseSync(file);
    db.exec(`CREATE TABLE records (id TEXT PRIMARY KEY, created_at TEXT, payload TEXT);
      CREATE TABLE labels (record_id TEXT PRIMARY KEY, verdict TEXT, expected TEXT, profile TEXT, intensity TEXT, categories TEXT, split TEXT)`);
    const record = db.prepare('INSERT INTO records VALUES (?, ?, ?)');
    const label = db.prepare('INSERT INTO labels VALUES (?, ?, ?, ?, ?, ?, ?)');
    record.run('live', '1', JSON.stringify({ raw_transcript: 'raw', output: 'Raw.', prompt_inputs: { text: 'raw text', profile: 'casual', intensity: 'light', instructions: 'Keep it.', evidence: '' }, settings: { style_prompt_instructions: { casual: 'My tone.' } } }));
    record.run('old', '2', JSON.stringify({ raw_transcript: 'old raw', output: 'Old.' }));
    record.run('old-set', '3', JSON.stringify({ raw_transcript: 'old raw', output: 'Old.' }));
    label.run('live', 'good', null, null, null, '["list"]', 'dev');
    label.run('old', 'bad', 'Older.', null, null, '[]', 'dev');
    label.run('old-set', 'bad', 'Older.', 'formal', 'medium', '[]', 'holdout');
    db.close();
    const before = fs.readFileSync(file);
    const { cases: found, skipped } = archiveCases(file);
    assert.deepEqual(found.map((entry) => [entry.id, entry.spoken, entry.expected, entry.split, entry.partial]), [['live', 'raw text', 'Raw.', 'dev', false], ['old-set', 'old raw', 'Older.', 'holdout', true]]);
    assert.deepEqual(found[0].style, { cleanup: null, tone: 'My tone.' });
    assert.equal(skipped[0].id, 'old');
    assert.match(skipped[0].reason, /tone or cleanup level/);
    assert.ok(before.equals(fs.readFileSync(file)));
  } finally { fs.rmSync(directory, { recursive: true, force: true }); }
});

test('private results cannot be written inside a checkout', () => {
  assert.throws(() => assertOutsideRepository(path.join(import.meta.dirname, 'results')), /Git checkout/);
  assert.doesNotThrow(() => assertOutsideRepository(path.join(os.tmpdir(), 'verenu-benchmark')));
});

test('every made-up case is usable, and both splits cover every type', () => {
  const found = fixtureCases(path.join(import.meta.dirname, '..', 'fixtures', 'prompt-benchmark.json'));
  assert.equal(new Set(found.map((entry) => entry.id)).size, found.length);
  for (const entry of found) assert.equal(score({ expected: entry.expected, output: entry.expected, spoken: [entry.spoken] }).pass, true, entry.id);
  for (const type of ['long_ramble', 'self_correction', 'names_jargon', 'list', 'spoken_command', 'instruction_like']) {
    for (const split of ['dev', 'holdout']) assert.ok(found.some((entry) => entry.split === split && entry.categories.includes(type)), `${type} ${split}`);
  }
});
