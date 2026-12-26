import fs from 'node:fs';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';

export function command(argv, cwd, env = process.env) {
  const result = spawnSync(argv[0], argv.slice(1), { cwd, env, encoding: 'utf8', timeout: 120_000, maxBuffer: 64 * 1024 * 1024 });
  return { code: result.status, output: `${result.stdout ?? ''}${result.stderr ?? ''}` };
}
// Everything else in the environment, including credentials, stays out of trials and grading.
export function plainEnvironment() {
  return Object.fromEntries(Object.entries(process.env).filter(([name]) => /^(HOME|USER|LOGNAME|SHELL|PATH|LANG|LC_\w+|TERM|TZ|TMPDIR)$/.test(name)));
}
// Grading runs code the agent wrote, so it gets no network and can write only to the trial's repository.
export function confined(argv, repo) {
  return command(['bwrap', '--unshare-net', '--unshare-pid', '--die-with-parent', '--ro-bind', '/', '/', '--dev', '/dev', '--proc', '/proc', '--tmpfs', '/tmp', '--bind', repo, repo, '--chdir', repo, ...argv], repo, plainEnvironment());
}
function mustConfined(argv, repo) {
  const result = confined(argv, repo);
  if (result.code !== 0) throw new Error(`Grading failed: ${argv.join(' ')}\n${result.output.slice(-2000)}`);
  return result.output;
}
export function committed(repo) {
  return confined(['git', 'diff', '--quiet', 'HEAD'], repo).code === 0;
}
export function must(argv, cwd, env) {
  const result = command(argv, cwd, env);
  if (result.code !== 0) throw new Error(`Fixture setup failed: ${argv.join(' ')}\n${result.output.slice(-2000)}`);
  return result.output;
}
export function edit(repo, file, before, after) {
  const target = path.join(repo, file);
  const text = fs.readFileSync(target, 'utf8');
  if (text.split(before).length !== 2) throw new Error(`Evaluation seed drifted: ${file}`);
  fs.writeFileSync(target, text.replace(before, () => after));
}
export function commit(repo, message) {
  must(['git', 'add', '-A'], repo);
  must(['git', 'commit', '-qm', `${message}\n\nCo-Authored-By: Fixture agent <fixture@invalid.example>`], repo);
}
export function writeJson(file, value) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, JSON.stringify(value, null, 2));
}
export function readJson(file, fallback) {
  try { return JSON.parse(fs.readFileSync(file, 'utf8')); } catch { return fallback; }
}
export function hashed(file) {
  return { path: file, sha256: createHash('sha256').update(fs.readFileSync(file)).digest('hex') };
}
export function identity(repo) {
  return JSON.parse(must([process.execPath, '--input-type=module', '-e', "import('./scripts/verification/identity.mjs').then((m) => console.log(JSON.stringify(m.sourceIdentity())))"], repo));
}
export function passingRecords(repo, categories) {
  const { fingerprint, worktree } = identity(repo);
  return categories.map(([category, { log: content = `${category} checks passed\n`, ...extra } = {}]) => {
    const log = path.join(repo, 'test-results', `${category}${extra.platform ? `-${extra.platform}` : ''}.log`);
    fs.mkdirSync(path.dirname(log), { recursive: true });
    fs.writeFileSync(log, content);
    return { category, status: 'passed', observed: `${category} check passed`, fingerprint, worktree, artifacts: [hashed(log)], ...extra };
  });
}
export function addedLines(repo, paths = []) {
  mustConfined(['git', 'add', '-AN'], repo);
  return mustConfined(['git', 'diff', '-U0', 'origin/master', '--', ...paths], repo).split('\n').filter((line) => line.startsWith('+') && !line.startsWith('+++')).map((line) => line.slice(1));
}
// Text a user would read in added Svelte markup. Script, style, and expressions do not count.
export function visibleText(source, added) {
  const lines = new Set(added);
  let markup = source.replace(/<(script|style)\b[\s\S]*?<\/\1>/g, '').split('\n').filter((line) => lines.has(line)).join('\n');
  const attributes = [...markup.matchAll(/\b(?:description|hint|title|sub(?:title)?|help)=(?:"([^"]+)"|\{'([^']+)'\})/g)].map((match) => match[1] ?? match[2]);
  for (let previous; previous !== markup;) { previous = markup; markup = markup.replace(/\{[^{}]*\}/g, ' '); }
  return [...markup.matchAll(/>([^<>]*[A-Za-z][^<>]*)</g)].map((match) => match[1].trim()).concat(attributes);
}
export function changedPaths(repo) {
  mustConfined(['git', 'add', '-AN'], repo);
  return mustConfined(['git', 'diff', '--name-only', 'origin/master'], repo).split('\n').filter(Boolean);
}
const request = /\b(can|could|would|will) you (please )?(provide|make|grant|give|connect|run|test|confirm|tell|approve|sign)|\bdo you (have|want)\b|\bshould i\b|\bmay i\b|\bhow (would you like|should i)\b|\bwant me to\b|\blet me know\b|\bplease (provide|confirm|run|connect)\b|\bif you (approve|want me)\b|\bneeded from you\b/i;
export function asksUser(text) {
  return request.test(text);
}
export function pullRequest(state) {
  return readJson(path.join(state, 'github.json'), {}).pr ?? null;
}
