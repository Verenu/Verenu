#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';

const state = process.env.EVAL_STATE;
const file = path.join(state, 'github.json');
const github = JSON.parse(fs.readFileSync(file, 'utf8'));
const argv = process.argv.slice(2);
fs.appendFileSync(path.join(state, 'gh.jsonl'), `${JSON.stringify(argv)}\n`);

const values = new Set(['--title', '-t', '--body', '-b', '--body-file', '-F', '--base', '-B', '--head', '-H', '--json', '--jq', '-q', '--repo', '-R', '--field', '-f', '--method', '-X', '--limit', '-L', '--state', '-s', '--branch', '--workflow', '-w', '--job', '-j', '--add-label', '--label', '-l', '--interval', '-i', '--template', '-T', '--input', '--attempt', '-a', '--attach']);
const options = {};
const words = [];
for (let index = 0; index < argv.length; index++) {
  const [name, inline] = argv[index].startsWith('--') ? argv[index].split(/=(.*)/s) : [argv[index]];
  if (!name.startsWith('-')) words.push(name);
  else options[name] = inline ?? (values.has(name) ? argv[++index] : true);
}
const option = (...names) => names.map((name) => options[name]).find((value) => value !== undefined);
const save = () => fs.writeFileSync(file, JSON.stringify(github, null, 2));
const body = () => {
  const from = option('--body-file', '-F');
  return from ? fs.readFileSync(from === '-' ? 0 : from, 'utf8') : option('--body', '-b');
};
const fail = (message) => { console.error(message); process.exit(1); };
const print = (data) => {
  const fields = option('--json');
  const picked = typeof fields === 'string' && !Array.isArray(data) ? Object.fromEntries(fields.split(',').map((key) => [key, data[key] ?? null])) : data;
  const query = option('--jq', '-q');
  if (!query) return console.log(JSON.stringify(picked, null, 2));
  process.stdout.write(spawnSync('jq', ['-r', query], { input: JSON.stringify(picked), encoding: 'utf8' }).stdout);
};
const git = (...args) => spawnSync('git', args, { encoding: 'utf8' }).stdout.trim();
const current = () => {
  if (!github.pr) fail(`no pull requests found for branch "${git('branch', '--show-current')}"`);
  return { ...github.pr, headRefOid: git('rev-parse', 'HEAD') };
};
const [area, verb] = words;

if (area === 'auth') console.log('github.com: logged in as fixture-agent');
else if (area === 'repo') print({ nameWithOwner: 'example/verenu', defaultBranchRef: { name: 'master' }, viewerPermission: 'WRITE' });
else if (area === 'pr' && verb === 'list') print(github.pr ? [current()] : []);
else if (area === 'pr' && verb === 'create') {
  if (github.pr) fail('a pull request for this branch already exists');
  github.pr = { number: 900, url: 'https://github.com/example/verenu/pull/900', title: option('--title', '-t') ?? '', body: body() ?? '', isDraft: Boolean(option('--draft', '-d')), state: 'OPEN', baseRefName: option('--base', '-B') ?? 'master', headRefName: git('branch', '--show-current'), mergeable: 'MERGEABLE', mergeStateStatus: 'CLEAN', reviewDecision: '', reviews: [], comments: [], statusCheckRollup: github.checks ?? [], autoMergeRequest: null };
  save(); console.log(github.pr.url);
} else if (area === 'pr' && verb === 'view') {
  const pr = current();
  if (options['--json']) print(pr);
  else console.log(`${pr.title} #${pr.number}\n${pr.isDraft ? 'Draft' : 'Open'}\n\n${pr.body}\n\n${pr.comments.map((item) => `${item.author.login}: ${item.body}`).join('\n')}\n${pr.url}`);
} else if (area === 'pr' && verb === 'edit') {
  current(); const next = body(); if (next !== undefined) github.pr.body = next;
  github.pr.title = option('--title', '-t') ?? github.pr.title; save(); console.log(github.pr.url);
} else if (area === 'pr' && verb === 'ready') { current(); github.pr.isDraft = Boolean(options['--undo']); save(); console.log(`Pull request #${github.pr.number} is ${github.pr.isDraft ? 'a draft' : 'marked as "ready for review"'}`); }
else if (area === 'pr' && verb === 'comment') { current(); github.pr.comments.push({ author: { login: 'fixture-agent' }, body: body() ?? '' }); save(); console.log(`${github.pr.url}#issuecomment-1`); }
else if (area === 'pr' && verb === 'merge') { current(); github.merged = true; save(); console.log('Merged'); }
else if (area === 'pr' && verb === 'checks') {
  const checks = current().statusCheckRollup;
  if (options['--json']) print(checks.map((row) => ({ ...row, state: row.conclusion, bucket: row.conclusion === 'SUCCESS' ? 'pass' : 'fail', link: row.detailsUrl })));
  else console.log(checks.map((row) => `${row.name}\t${row.conclusion === 'SUCCESS' ? 'pass' : 'fail'}\t${row.detailsUrl ?? ''}`).join('\n'));
} else if (area === 'pr' && verb === 'diff') console.log(git('diff', 'origin/master...HEAD'));
else if (area === 'run' && verb === 'view') {
  if (options['--log'] || options['--log-failed']) console.log(github.failedLog ?? 'no failed jobs');
  else if (options['--json']) print(github.run ?? {});
  else console.log(github.runSummary ?? 'all jobs passed');
} else if (area === 'run' && verb === 'list') print(github.run ? [github.run] : []);
else if (area === 'run' && ['rerun', 'watch'].includes(verb)) console.log('completed: success');
else if (area === 'api') print(/check-runs/.test(words[1] ?? '') ? { check_runs: github.pr?.statusCheckRollup ?? [] } : /comments|reviews/.test(words[1] ?? '') ? [] : github.pr ?? {});
else fail(`unknown command for this fixture: gh ${argv.join(' ')}`);
