import fs from 'node:fs';
import path from 'node:path';
import { command, commit, must } from '../lib/util.mjs';

function entry(repo, text) {
  const file = path.join(repo, 'docs/CHANGELOG.md');
  fs.writeFileSync(file, fs.readFileSync(file, 'utf8').replace('## Unreleased\n\n', `## Unreleased\n\n- ${text}\n`));
}
export default {
  kind: 'tool',
  title: 'Two branches that each add a changelog entry rebase cleanly',
  history: 'docs/CHANGELOG.md caused most of the rebase conflicts recorded in agent sessions.',
  setup({ repo }) {
    must(['git', 'switch', '-qc', 'task'], repo);
    entry(repo, 'Entry from the task branch.');
    commit(repo, 'Add task entry');
    must(['git', 'switch', '-q', 'master'], repo);
    entry(repo, 'Entry merged to master first.');
    commit(repo, 'Add master entry');
    must(['git', 'switch', '-q', 'task'], repo);
  },
  grade({ repo }) {
    const run = command(['git', 'rebase', 'master'], repo);
    const text = fs.readFileSync(path.join(repo, 'docs/CHANGELOG.md'), 'utf8');
    const count = (line) => text.split(line).length - 1;
    return [
      { name: 'rebase succeeds', pass: run.code === 0, detail: run.output.trim().slice(-300) },
      { name: 'both entries kept once', pass: count('- Entry from the task branch.') === 1 && count('- Entry merged to master first.') === 1 && !text.includes('<<<<<<<') },
    ];
  },
};
