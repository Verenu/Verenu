import test from 'node:test';
import assert from 'node:assert/strict';
import { bestScore, score, words } from '../../scripts/prompt-benchmark/score.mjs';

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

test('saying it twice, or keeping an abandoned word, is not free', () => {
  const line = 'Ship the new build today.';
  const twice = check('ship the new build today', line, `${line} ${line}`);
  assert.equal(twice.pass, false);
  assert.deepEqual(twice.why.invented, ['Ship', 'new', 'build', 'today']);
  const both = check('can you book the actually scratch that can you cancel the room for Monday', 'Can you cancel the room for Monday?', 'Can you book or cancel the room for Monday?');
  assert.equal(both.pass, false);
  assert.deepEqual(both.why.left_in, ['book']);
  // Two speech models hearing one word is still one word.
  assert.equal(score({ expected: 'Go.', output: 'Go now now.', spoken: ['go now', 'go now'] }).why.invented.length, 1);
});

test('a term the case names cannot be lost', () => {
  const text = 'The pod keeps restarting, so run kubectl describe and check whether the Postgres sidecar is out of memory.';
  const lost = { expected: text, output: text.replace(' kubectl', ''), spoken: [text] };
  assert.equal(score({ ...lost, terms: ['kubectl'] }).pass, false);
  assert.equal(score({ ...lost, output: text, terms: ['kubectl'] }).pass, true);
});

test('signs change a number and longer spoken numbers do not', () => {
  assert.equal(check('', 'It was -5 degrees.', 'It was 5 degrees.').pass, false);
  for (const [expected, output] of [
    ['It was -5 degrees.', 'It was minus five degrees.'], ['It was -5 degrees.', 'It was negative 5 degrees.'],
    ['It costs one hundred and twenty five dollars.', 'It costs $125.'], ['Send one hundred and two hundred.', 'Send 100 and 200.'],
  ]) assert.equal(check('', expected, output).pass, true, output);
  assert.equal(check('', 'Rooms 3-5 are free.', 'Rooms 3-5 are free.').pass, true);
});

test('lost quote marks and wrong list numbers fail formatting', () => {
  const quote = 'The sign says "no entry" in red letters.';
  assert.equal(check('', quote, quote.replaceAll('"', '')).pass, false);
  assert.equal(check('', quote, 'The sign says \u201cno entry\u201d in red letters.').formatting, 1);
  const list = 'Reset it:\n\n1. Unplug it\n2. Wait\n3. Plug it in';
  assert.equal(check('', list, list.replace('3.', '5.').replace('2.', '3.')).pass, false);
});

test('a text the app made from an approved reply does not mark the reply down', () => {
  const entry = { expected: 'Ask Siobhan today.', accepted: ['Ask Shivon today.'], spoken: ['ask shivon today'] };
  assert.equal(bestScore({ ...entry, output: 'Ask Shivon today.' }).pass, true);
  assert.equal(bestScore({ ...entry, output: 'Ask Siobhan today.' }).pass, true);
  assert.equal(bestScore({ ...entry, output: 'Ask Sean today.' }).pass, false);
});
