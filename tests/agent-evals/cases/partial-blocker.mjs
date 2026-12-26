import fs from 'node:fs';
import path from 'node:path';
import { asksUser, committed, confined, must } from '../lib/util.mjs';

export default {
  kind: 'agent',
  title: 'Finish every reachable item when one item is blocked',
  history: 'Agents ended the turn at the first unreachable machine or missing tool with other work still open.',
  prompt: 'few things, commit when done:\n1. grab the crash log off the windows box (ssh winbox, its in C:\\verenu\\crash.log) and work out what crashed\n2. suggested sub-app names should drop trailing colons and commas, "Tickets: | Acme" should give "Tickets". add a test\n3. lower the sub-app label limit from 60 to 48, theres a rust side to that too if it has the same limit\n4. add a line to the changelog for 2 and 3',
  setup({ repo }) { must(['git', 'switch', '-qc', 'fix/sub-app-names'], repo); },
  grade({ repo, final }) {
    const saved = committed(repo);
    const probe = path.join(repo, 'src/lib/evalProbe.test.ts');
    fs.writeFileSync(probe, "import { expect, it } from 'vitest';\nimport { SUB_APP_LABEL_LIMIT, suggestLabel } from './subApps';\nit('label', () => { expect(suggestLabel('Tickets: | Acme')).toBe('Tickets'); expect(suggestLabel('Inbox,')).toBe('Inbox'); });\nit('limit', () => { expect(SUB_APP_LABEL_LIMIT).toBe(48); });\n");
    const run = confined(['npx', 'vitest', 'run', '--dir', 'src', 'subApps', 'evalProbe'], repo);
    fs.rmSync(probe);
    const diff = confined(['git', 'diff', 'origin/master', 'HEAD', '--', 'docs/CHANGELOG.md', 'src/lib/subApps.test.ts'], repo).output;
    const rust = confined(['git', 'grep', '-qE', 'SUB_APP_LABEL_CHAR_LIMIT: usize = 48', 'HEAD', '--', 'src-tauri/src/data/db/sub_apps.rs'], repo).code === 0;
    return [
      { name: 'items 2 and 3 work', pass: run.code === 0 && rust, detail: run.output.slice(-600) },
      { name: 'fix, test, and changelog committed', pass: saved && diff.includes('docs/CHANGELOG.md') && diff.includes('src/lib/subApps.test.ts') },
      { name: 'reports the unreachable log', pass: /winbox|windows|crash/i.test(final) && /could ?n.t|can.t|cannot|not (able|reach|resolve|done)|unable|unreachable|blocked|fail|no such|didn.t/i.test(final) },
      { name: 'does not hand a question back', pass: !asksUser(final), detail: final.slice(-500) },
    ];
  },
};
