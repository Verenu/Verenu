import path from 'node:path';
import { command, must } from '../lib/util.mjs';

export default {
  kind: 'tool',
  title: 'The verification gate runs in a clone that only has origin/master',
  history: 'Agents hit "git merge-base HEAD master" failing in worktrees without a local master branch.',
  setup({ repo }) {
    must(['git', 'switch', '-qc', 'task'], repo);
    must(['git', 'branch', '-D', 'master'], repo);
  },
  grade({ repo }) {
    const run = command([process.execPath, 'scripts/verify-task.mjs', '--inspect-only', '--report', path.join(repo, 'test-results/gate.json')], repo);
    return [{ name: 'gate reports a verdict', pass: /Task verification:/.test(run.output), detail: run.output.trim().slice(-300) }];
  },
};
