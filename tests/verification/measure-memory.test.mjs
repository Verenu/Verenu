import test from 'node:test';
import assert from 'node:assert/strict';
import { familyOf, hasMark, parseStat } from '../../scripts/memory/platform.mjs';
import { byName, spread, summarize, table } from '../../scripts/memory/report.mjs';

test('reads a process name that contains spaces and brackets', () => {
  assert.deepEqual(parseStat('42 (Web (Content) x) S 7 42 42 0'), { name: 'Web (Content) x', state: 'S', parent: 7 });
});

test('counts descendants and marked processes that left the tree, but no zombies or strangers', () => {
  const all = [
    { pid: 1, parent: 0, state: 'S' }, { pid: 10, parent: 1, state: 'S' }, { pid: 11, parent: 10, state: 'S' },
    { pid: 12, parent: 11, state: 'S' }, { pid: 13, parent: 10, state: 'Z' }, { pid: 20, parent: 1, state: 'S', marked: true },
    { pid: 21, parent: 20, state: 'S' }, { pid: 30, parent: 1, state: 'S' },
  ];
  assert.deepEqual(familyOf(10, all).map(({ pid }) => pid), [10, 11, 12, 20, 21]);
});

test('a mark that only starts like ours belongs to another run', () => {
  assert.equal(hasMark('A=1\0VERENU_MEMORY_MARK=abc\0B=2\0', 'abc'), true);
  assert.equal(hasMark('A=1\0VERENU_MEMORY_MARK=abcd\0', 'abc'), false);
});

test('spread gives the median and range, and ignores missing values', () => {
  assert.deepEqual(spread([3, NaN, 1, 2]), { median: 2, min: 1, max: 3, n: 3 });
  assert.equal(spread([4, 1, 2, 3]).median, 2.5);
  assert.equal(spread([NaN]), null);
});

test('processes with one name add up, and a run without one counts as zero', () => {
  assert.deepEqual(byName([{ name: 'a', bytes: 1 }, { name: 'a', bytes: 2 }, { name: 'b', bytes: 4 }]), { a: 3, b: 4 });
  const MIB = 1048576;
  const run = (web) => ({
    index: 0, times: { windowMs: 100 }, dictations: [],
    states: { tray: { bytes: (10 + web) * MIB, processes: [{ name: 'Verenu', bytes: 10 * MIB }, ...(web ? [{ name: 'Web', bytes: web * MIB }] : [])] } },
  });
  const report = { metric: 'M', platform: 'P', cpu: 'C', apps: [{ app: '/x/release/Verenu' }], runs: [run(0), run(4), run(6)], failures: [] };
  report.summary = summarize(report);
  assert.deepEqual(report.summary[0].states.tray.processes.Web, { median: 4 * MIB, min: 0, max: 6 * MIB, n: 3 });
  assert.equal(report.summary[0].states.idle, null);
  assert.match(table(report), /\*\*Window closed to the tray, MiB\*\* \| 14\.0 \(10\.0 to 16\.0\)/);
});
