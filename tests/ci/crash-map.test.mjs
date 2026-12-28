import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import test from 'node:test';
import { build } from 'vite';
import { buildCrashMap } from '../../scripts/crash-map.mjs';

const root = resolve(import.meta.dirname, '../..');

/** The same walk as `CrashMap::source_at` in crash_location.rs. */
function sourceAt(map, chunk, line, column) {
  const at = [0, 0, 0, 0];
  let found = null;
  const steps = map.chunks[chunk];
  for (let i = 0; i < steps.length; i += 4) {
    at[1] = steps[i] === 0 ? at[1] + steps[i + 1] : steps[i + 1];
    at[0] += steps[i];
    at[2] += steps[i + 2];
    at[3] += steps[i + 3];
    if (at[0] > line - 1 || (at[0] === line - 1 && at[1] > column - 1)) break;
    found = at[0] === line - 1 ? { file: map.files[at[2]], line: at[3] } : null;
  }
  return found;
}

test('paths outside src are not kept in the crash map', () => {
  const sources = ['node_modules/svelte/a.js', '/home/sample/src/b.ts', 'C:/Users/sample/src/c.ts', 'src/../../sample/d.ts', 'src/lib/e.ts'];
  // One segment for each source, all on generated line 1.
  const map = buildCrashMap([['assets/x.js', { sources, mappings: 'AAAA,CCAA,CCAA,CCAA,CCAA' }]]);
  assert.deepEqual(map.files, ['', 'src/lib/e.ts']);
  assert.equal(sourceAt(map, 'x.js', 1, 2).file, '');
  assert.deepEqual(sourceAt(map, 'x.js', 1, 5), { file: 'src/lib/e.ts', line: 1 });
});

test('each built line keeps its own mapping', () => {
  // The same source line on built lines 1 and 3, and nothing on line 2.
  const map = buildCrashMap([['assets/x.js', { sources: ['src/lib/e.ts'], mappings: 'AAAA;;AAAA' }]]);
  assert.deepEqual(sourceAt(map, 'x.js', 1, 1), { file: 'src/lib/e.ts', line: 1 });
  assert.equal(sourceAt(map, 'x.js', 2, 1), null);
  assert.deepEqual(sourceAt(map, 'x.js', 3, 1), { file: 'src/lib/e.ts', line: 1 });
});

test('the built interface ships a crash map that finds real source lines, and no source maps', async () => {
  const outDir = mkdtempSync(join(tmpdir(), 'verenu-crash-map-'));
  try {
    await build({ root, logLevel: 'error', build: { outDir, emptyOutDir: true } });
    const text = readFileSync(join(outDir, 'crash-map.json'), 'utf8');
    const map = JSON.parse(text);
    assert.deepEqual(readdirSync(join(outDir, 'assets')).filter((name) => name.endsWith('.map')), []);
    for (const file of map.files.slice(1)) assert.match(file, /^src\/[\w./-]+\.(ts|js|svelte|svg)$/);
    assert.ok(map.files.length > 100);
    assert.deepEqual(Object.keys(map), ['files', 'chunks']);

    // A string that is in exactly one source line must map back to that line.
    const marker = 'Could not save your key on this device';
    const source = readFileSync(join(root, 'src/lib/setup/setupFlow.svelte.ts'), 'utf8').split(/\r?\n/);
    const wanted = source.findIndex((line) => line.includes(marker)) + 1;
    const hit = readdirSync(join(outDir, 'assets')).filter((name) => name.endsWith('.js')).flatMap((name) => {
      const lines = readFileSync(join(outDir, 'assets', name), 'utf8').split('\n');
      return lines.flatMap((line, index) => (line.includes(marker) ? [[name, index + 1, line.indexOf(marker) + 1]] : []));
    });
    assert.ok(hit.some((position) => {
      const found = sourceAt(map, ...position);
      return found.file === 'src/lib/setup/setupFlow.svelte.ts' && found.line === wanted;
    }), `${marker} did not map to setupFlow.svelte.ts:${wanted}`);
  } finally {
    rmSync(outDir, { recursive: true, force: true });
  }
});
