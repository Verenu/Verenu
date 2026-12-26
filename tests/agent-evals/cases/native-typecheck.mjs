import { command } from '../lib/util.mjs';

export default {
  kind: 'tool',
  title: 'The project tsconfig loads in the native TypeScript compiler',
  history: 'The global instructions require tsc-rs, which rejected baseUrl and non-relative path aliases.',
  requires: 'tsc-rs',
  setup() {},
  grade({ repo }) {
    const run = command(['tsc-rs', '--noEmit', '-p', 'tsconfig.json'], repo);
    const config = run.output.split('\n').filter((line) => /tsconfig[\w.]*\.json\(/.test(line));
    return [{ name: 'no tsconfig errors', pass: config.length === 0 && (run.code === 0 || /error TS\d+/.test(run.output)), detail: config.join('\n') || run.output.slice(-300) || 'configuration accepted' }];
  },
};
