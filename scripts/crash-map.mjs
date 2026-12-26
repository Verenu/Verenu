import { existsSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, relative, resolve } from 'node:path';
import { decode } from '@jridgewell/sourcemap-codec';

export const CRASH_MAP_FILE = 'crash-map.json';

/** `path` if it is an interface source, relative to the repository, or '' for anything else. */
function repoSource(path = '') {
  return /^src\/[\w./-]+$/.test(path) && !path.includes('..') ? path : '';
}

/**
 * Reduces source maps to what a crash report may carry: which source file and
 * line a position in a built chunk came from. No source text, names, or paths
 * outside `src/` are kept. Each map's `sources` are relative to the repository.
 *
 * Each chunk is a flat list of steps: line, column, file, and source line, each
 * relative to the step before it. Columns restart on a new line. File 0 means
 * "not Verenu source".
 */
export function buildCrashMap(maps) {
  const files = [''];
  const chunks = {};
  for (const [chunk, map] of maps) {
    const steps = [];
    const last = { line: 0, column: 0, file: 0, source: 0 };
    decode(map.mappings).forEach((segments, line) => {
      for (const segment of segments) {
        const path = segment.length > 1 ? repoSource(map.sources[segment[1]]) : '';
        let file = files.indexOf(path);
        if (file === -1) file = files.push(path) - 1;
        const source = file ? segment[2] + 1 : 0;
        if (steps.length && line === last.line && file === last.file && source === last.source) continue;
        const column = segment[0];
        steps.push(line - last.line, line === last.line ? column - last.column : column, file - last.file, source - last.source);
        Object.assign(last, { line, column, file, source });
      }
    });
    chunks[chunk.split('/').pop()] = steps;
  }
  return { files, chunks };
}

/** Emits the crash map and, unless `keepMaps` is set, deletes the source maps it was built from. */
export function crashMapPlugin({ keepMaps = false } = {}) {
  let root;
  return {
    name: 'verenu-crash-map',
    apply: 'build',
    enforce: 'post',
    configResolved(config) {
      root = config.root;
    },
    // Reads the finished files, because Vite still edits chunks while it bundles.
    writeBundle(options, bundle) {
      const maps = Object.values(bundle).flatMap((output) => {
        const path = resolve(options.dir, `${output.fileName}.map`);
        if (output.type !== 'chunk' || !existsSync(path)) return [];
        const map = JSON.parse(readFileSync(path, 'utf8'));
        const sources = map.sources.map((source) => relative(root, resolve(dirname(path), source)).replaceAll('\\', '/'));
        if (!keepMaps) rmSync(path);
        return [[output.fileName, { mappings: map.mappings, sources }]];
      });
      if (!maps.length) this.error('no source maps to build the crash map from');
      writeFileSync(resolve(options.dir, CRASH_MAP_FILE), JSON.stringify(buildCrashMap(maps)));
    },
  };
}
