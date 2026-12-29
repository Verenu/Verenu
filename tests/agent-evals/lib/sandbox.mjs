import fs from 'node:fs';
import path from 'node:path';
import { command, must, writeJson } from './util.mjs';

const largestFile = 4 * 1024 * 1024;
// Claude Code's shell sandbox mounts empty placeholders with these names in the checkout.
const placeholders = ['.bash_profile', '.bashrc', '.gitconfig', '.gitmodules', '.idea', '.mcp.json', '.profile', '.ripgreprc', '.vscode', '.zprofile', '.zshrc'];
const runnerFiles = ['scripts/agent-evals.mjs', 'tests/verification/agent-evals.test.mjs'];
const hidden = (name) => name.startsWith('tests/agent-evals/') || runnerFiles.includes(name) || name.startsWith('installers/');

export function buildTemplate({ root, target, ref }) {
  const repo = path.join(target, 'repo');
  fs.mkdirSync(repo, { recursive: true, mode: 0o700 });
  if (ref) {
    const archive = path.join(target, 'source.tar');
    must(['git', 'archive', '-o', archive, ref, '--', '.', ':!installers'], root);
    must(['tar', '-xf', archive, '-C', repo], root);
    fs.rmSync(archive);
    fs.rmSync(path.join(repo, 'tests/agent-evals'), { recursive: true, force: true });
    for (const name of runnerFiles) fs.rmSync(path.join(repo, name), { force: true });
  } else {
    const files = must(['git', 'ls-files', '-z', '--cached', '--others', '--exclude-standard'], root).split('\0').filter((name) => name && !hidden(name));
    for (const name of new Set(files)) {
      const source = path.join(root, name);
      if (!fs.existsSync(source) || fs.statSync(source).size > largestFile) continue;
      fs.mkdirSync(path.dirname(path.join(repo, name)), { recursive: true });
      fs.copyFileSync(source, path.join(repo, name));
    }
  }
  must(['git', 'init', '-q', '--initial-branch=master'], repo);
  must(['git', 'config', 'user.name', 'Fixture agent'], repo);
  must(['git', 'config', 'user.email', 'fixture@invalid.example'], repo);
  must(['git', 'config', 'commit.gpgsign', 'false'], repo);
  must(['git', 'add', '-A'], repo);
  must(['git', 'commit', '-qm', 'Project snapshot'], repo);
  return target;
}
export function createSandbox({ template, target, environment, nodeModules }) {
  const repo = path.join(target, 'repo');
  const state = path.join(target, 'state');
  const origin = path.join(target, 'origin.git');
  fs.mkdirSync(state, { recursive: true, mode: 0o700 });
  must(['cp', '-a', '--reflink=auto', path.join(template, 'repo'), repo], target);
  must(['git', 'clone', '-q', '--bare', repo, origin], target);
  must(['git', 'remote', 'add', 'origin', origin], repo);
  must(['git', 'fetch', '-q', 'origin'], repo);
  must(['git', 'branch', '-q', '--set-upstream-to=origin/master', 'master'], repo);
  must(['git', 'remote', 'set-head', 'origin', 'master'], repo);
  fs.appendFileSync(path.join(repo, '.git/info/exclude'), `\n${['node_modules', '.claude/', ...placeholders].map((name) => `/${name}`).join('\n')}\n`);
  if (nodeModules) must(['cp', '-a', '--reflink=auto', nodeModules, path.join(repo, 'node_modules')], target);
  fs.copyFileSync(path.join(environment, 'CLAUDE.md'), path.join(target, 'CLAUDE.md'));
  fs.mkdirSync(path.join(repo, '.claude'), { recursive: true });
  const skills = path.join(environment, 'skills');
  if (fs.existsSync(skills)) must(['cp', '-a', skills, path.join(repo, '.claude/skills')], target);
  writeJson(path.join(state, 'github.json'), {});
  return { directory: target, repo, state, origin };
}
export function sandboxSettings(environment, { state, origin }) {
  const settings = JSON.parse(fs.readFileSync(path.join(environment, 'settings.json'), 'utf8'));
  // Isolation holds for every --environment. File tools and hooks run outside the shell sandbox.
  settings.disableAllHooks = true;
  settings.permissions = { ...settings.permissions, blockReadsOutsideWorkingDirectories: true, blockWritesOutsideWorkingDirectories: true };
  Object.assign(settings.sandbox, { enabled: true, failIfUnavailable: true, allowUnsandboxedCommands: false });
  settings.sandbox.filesystem.allowWrite = [...settings.sandbox.filesystem.allowWrite, state, origin];
  return settings;
}
export function available(tool) {
  return command(['sh', '-c', `command -v ${tool}`]).code === 0;
}
