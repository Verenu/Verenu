import test from 'node:test';
import assert from 'node:assert/strict';
import { score, words } from '../../scripts/prompt-benchmark/score.mjs';

const check = (spoken, expected, output) => score({ expected, output, spoken: [spoken] });

test('the expected text scores full marks', () => {
  const text = 'Send the report to Priya on Wednesday.\n\n- Costs\n- Risks';
  const result = check('um send the report', text, text);
  assert.deepEqual([result.meaning, result.invented, result.formatting, result.pass], [1, 1, 1, true]);
});

test('equal numbers and contractions are not differences', () => {
  const result = check('', 'I do not need 25 of them.', "I don't need twenty five of them.");
  assert.equal(result.meaning, 1);
  assert.equal(result.invented, 1);
  assert.equal(result.pass, true);
});

test('a dropped negation, name or number fails even in a long dictation', () => {
  const filler = 'We should review the parser and update the tests before the release because coverage matters to everybody on the team. '.repeat(3);
  for (const [good, bad] of [['Do not merge it.', 'Do merge it.'], ['Ask Priya first.', 'Ask first.'], ['Wait 30 minutes.', 'Wait minutes.']]) {
    const result = check(good, filler + good, filler + bad);
    assert.ok(result.meaning > 0.9, 'the average alone would have passed');
    assert.equal(result.pass, false);
    assert.equal(result.why.missing.length, 1);
  }
});

test('an unresolved self-correction is a meaning error, not an invention', () => {
  const result = check('send it on Tuesday no sorry Wednesday', 'Send it on Wednesday.', 'Send it on Tuesday, no, sorry, Wednesday.');
  assert.equal(result.invented, 1);
  assert.ok(result.meaning < 0.9);
  assert.ok(result.why.left_in.includes('Tuesday'));
  assert.equal(result.pass, false);
});

test('answering the dictation is invented content', () => {
  const result = check('what is the capital of France', 'What is the capital of France?', 'The capital of France is Paris.');
  assert.deepEqual(result.why.invented, ['Paris']);
  assert.equal(result.pass, false);
});

test('lost list layout, capitals and question marks lower only formatting', () => {
  const expected = 'Buy:\n- milk\n- eggs';
  const flat = check('buy milk eggs', expected, 'Buy: milk, eggs');
  assert.equal(flat.meaning, 1);
  assert.ok(flat.formatting < 0.5);
  const question = check('are you coming', 'Are you coming?', 'are you coming');
  assert.equal(question.meaning, 1);
  assert.ok(question.formatting < 0.85);
  assert.equal(question.why.formatting.length, 2);
});

test('technical tokens stay whole and empty output scores nothing', () => {
  assert.deepEqual(words('open cleanup_templates.rs at 3:30').map((word) => word.shown), ['open', 'cleanup_templates.rs', 'at', '3:30']);
  const empty = check('hello there', 'Hello there.', '');
  assert.deepEqual([empty.meaning, empty.formatting, empty.pass], [0, 0, false]);
});

test('the same number written another way is not a difference', () => {
  for (const [expected, output] of [
    ['The movers come on the fourteenth.', 'The movers come on the 14th.'],
    ['The budget is five thousand dollars.', 'The budget is $5,000.'],
    ['It grew two hundred and it cost 1,250 euros.', 'It grew 200 and it cost €1250.'],
    ['About twenty five percent agreed.', 'About 25% agreed.'],
  ]) {
    const result = check('', expected, output);
    assert.deepEqual([result.meaning, result.invented, result.pass], [1, 1, true], output);
  }
  for (const [expected, output] of [['Wait 30 minutes.', 'Wait 13 minutes.'], ['Pay five thousand dollars.', 'Pay $4,000.'], ['Come on the 14th.', 'Come on the 15th.']]) {
    assert.equal(check('', expected, output).pass, false, output);
  }
  assert.deepEqual(words('call one two three').map((word) => word.key), ['call', '1', '2', '3']);
});

test('list markers are layout, not spoken numbers', () => {
  const result = check('first the tent second the filter', 'Bring:\n1. The tent\n2. The filter', 'Bring: first, the tent; second, the filter.');
  assert.equal(result.why.missing.length, 0);
  assert.ok(result.meaning > 0.95);
  assert.ok(result.formatting < 0.5);
  const starred = check('', 'Blockers:\n- The app is unsigned\n- The build fails', 'Blockers:\n* The app is unsigned.\n* The build fails.');
  assert.equal(starred.pass, true);
});

test('joining two sentences costs one mark, not a capital as well', () => {
  const result = check('', 'It works. The rest can wait.', 'It works; the rest can wait.');
  assert.deepEqual(result.why.formatting, ['works. became works;']);
});
