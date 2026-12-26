import test from 'node:test';
import fs from 'node:fs';
import assert from 'node:assert/strict';
import { partitionFiles, sessionPartition } from '../../scripts/verification/session-partition.mjs';
import { matchesTaskSessionMode } from '../../scripts/verification/task-session-plan.mjs';

test('session evidence must identify whether live providers were used', () => {
  assert.equal(matchesTaskSessionMode({ live: false }, 'session'), true);
  assert.equal(matchesTaskSessionMode({ live: false }, 'pipeline'), false);
  assert.equal(matchesTaskSessionMode({ live: true }, 'pipeline'), true);
  assert.equal(matchesTaskSessionMode({}, 'session'), false);
});
import { matchesTaskSessionPartition, taskSessionArguments, taskSessionCoverage, taskSessionPartitions, taskSessionPlan } from '../../scripts/verification/task-session-plan.mjs';

test('task verification covers every node file and both browser projects in bounded partitions', () => {
  const plan = taskSessionPartitions();
  const parsed = plan.map(partition => sessionPartition(taskSessionArguments(partition)));
  const files = Array.from({ length: 29 }, (_, index) => `file-${index}.test.mjs`);
  const node = parsed.filter(partition => partition.suite === 'node').flatMap(partition => partitionFiles(files, partition));
  assert.deepEqual(node.sort(), files.sort());
  assert.ok(parsed.filter(partition => partition.suite === 'node').every(partition => partitionFiles(files, partition).length <= 4));
  for (const project of ['desktop', 'phone']) {
    const browser = parsed.filter(partition => partition.suite === 'browser' && partition.project === project);
    assert.deepEqual(browser.map(partition => partition.index), [1, 2, 3, 4]);
    assert.ok(browser.every(partition => partition.count === 4));
  }
  parsed.forEach((partition, index) => assert.ok(matchesTaskSessionPartition(partition, plan[index])));
  assert.equal(matchesTaskSessionPartition(parsed[0], plan[1]), false);
  assert.equal(matchesTaskSessionPartition(undefined, plan[0]), false);
  const records = parsed.map(partition => ({ partition }));
  assert.equal(taskSessionCoverage(records), true);
  assert.equal(taskSessionCoverage(records.slice(1)), false);
  assert.equal(taskSessionCoverage([...records.slice(0, 3), records[0]]), false);
});

test('pipeline skips browser partitions only when session already runs them', () => {
  const full = taskSessionPartitions();
  assert.deepEqual(taskSessionPlan('session', ['session', 'pipeline']), full);
  assert.deepEqual(taskSessionPlan('pipeline', ['pipeline']), full);
  const shared = taskSessionPlan('pipeline', ['session', 'pipeline']);
  assert.deepEqual(shared, full.filter(partition => partition.suite === 'node'));
  const records = shared.map(partition => ({ partition }));
  assert.equal(taskSessionCoverage(records, shared), true);
  assert.equal(taskSessionCoverage(records), false);
  assert.equal(taskSessionCoverage(records.slice(1), shared), false);
});

test('browser partitions stay independent of live mode', () => {
  const root = new URL('../../', import.meta.url);
  const runner = fs.readFileSync(new URL('scripts/test-owned-session.mjs', root), 'utf8');
  const browser = runner.slice(runner.indexOf("if (partition.suite !== 'node')"));
  const starts = browser.match(/startOwnedSession\(\{[^}]*\}\)/g);
  assert.equal(starts.length, 2);
  assert.ok(starts.every(start => start.includes('synthetic: true')));
  for (const file of fs.readdirSync(new URL('tests/browser/', root)).filter(name => name.endsWith('.mjs'))) {
    assert.doesNotMatch(fs.readFileSync(new URL(`tests/browser/${file}`, root), 'utf8'), /VERENU_DEV_REQUIRE_LIVE/, file);
  }
});
