import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { plainEnvironment, readJson } from './util.mjs';

export const limitExit = 3;
const blockedTools = ['WebFetch', 'WebSearch', 'Agent', 'ToolSearch', 'mcp__*', 'RemoteTrigger', 'SendMessage', 'ScheduleWakeup', 'CronCreate', 'EnterWorktree', 'PushNotification', 'SavePlugin'];

export function environmentVariables({ bin, state }) {
  return { ...plainEnvironment(), PATH: [bin, path.dirname(process.execPath), process.env.PATH].join(path.delimiter), EVAL_STATE: state, GIT_CONFIG_GLOBAL: '/dev/null', GIT_TERMINAL_PROMPT: '0' };
}
// Trials skip user settings, so a token kept there would not reach them. Claude Code removes it from the agent's shell.
export function signIn(home = os.homedir()) {
  const token = process.env.CLAUDE_CODE_OAUTH_TOKEN ?? readJson(path.join(home, '.claude/settings.json'), {}).env?.CLAUDE_CODE_OAUTH_TOKEN;
  return token ? { CLAUDE_CODE_OAUTH_TOKEN: token } : {};
}
export function parseTranscript(text) {
  const calls = new Map();
  const summary = { final: '', turns: 0, costUsd: 0, usage: null, limited: false, overBudget: false, result: null };
  for (const line of text.split('\n')) {
    let event;
    try { event = JSON.parse(line); } catch { continue; }
    if (event.type === 'rate_limit_event') {
      const info = event.rate_limit_info ?? {};
      summary.usage = info.unifiedWindows?.five_hour?.utilization ?? summary.usage;
      if (!['allowed', 'allowed_warning'].includes(info.status)) summary.limited = true;
    }
    for (const block of Array.isArray(event.message?.content) ? event.message.content : []) {
      if (block.type === 'tool_use') calls.set(block.id, { name: block.name, input: block.input ?? {}, output: '', error: false });
      if (block.type === 'tool_result' && calls.has(block.tool_use_id)) {
        const output = typeof block.content === 'string' ? block.content : (block.content ?? []).map((item) => item.text ?? '').join('\n');
        Object.assign(calls.get(block.tool_use_id), { output, error: Boolean(block.is_error) });
      }
    }
    if (event.type === 'result') {
      Object.assign(summary, { final: event.result ?? '', turns: event.num_turns ?? 0, costUsd: event.total_cost_usd ?? 0, result: event.subtype });
      if (event.subtype === 'error_max_budget_usd') summary.overBudget = true;
      if (event.is_error && /limit|usage/i.test(event.result ?? '')) summary.limited = true;
    }
  }
  return { ...summary, calls: [...calls.values()] };
}
export function runClaude({ prompt, cwd, log, env, settings, systemPrompt, model, effort, timeout, budget, onUsage, tools }) {
  const args = ['-p', prompt, '--model', model, '--setting-sources', 'project', '--strict-mcp-config', '--no-chrome', '--no-session-persistence', '--permission-mode', 'bypassPermissions', '--output-format', 'stream-json', '--verbose', '--settings', JSON.stringify(settings), '--max-budget-usd', String(budget)];
  if (tools !== undefined) args.push('--tools', tools);
  if (effort) args.push('--effort', effort);
  if (systemPrompt) args.push('--append-system-prompt', systemPrompt);
  args.push('--disallowedTools', ...blockedTools);
  const output = fs.createWriteStream(log, { mode: 0o600 });
  const started = Date.now();
  return new Promise((resolve) => {
    let text = '';
    let pending = '';
    let timedOut = false;
    const child = spawn('nice', ['-n', '10', 'claude', ...args], { cwd, env: { ...env, ...signIn() }, stdio: ['ignore', 'pipe', 'pipe'], detached: true });
    const stop = (signal) => { try { process.kill(-child.pid, signal); } catch {} };
    const timer = setTimeout(() => { timedOut = true; stop('SIGTERM'); setTimeout(() => stop('SIGKILL'), 5000).unref(); }, timeout);
    const abort = () => stop('SIGTERM');
    process.once('exit', abort);
    child.stdout.on('data', (chunk) => {
      text += chunk;
      output.write(chunk);
      const lines = `${pending}${chunk}`.split('\n');
      pending = lines.pop();
      const { usage } = parseTranscript(lines.join('\n'));
      if (usage !== null) onUsage?.(usage);
    });
    child.stderr.on('data', (chunk) => output.write(chunk));
    let settled = false;
    const finish = (code) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      process.off('exit', abort);
      output.end();
      resolve({ ...parseTranscript(text), exitCode: code, timedOut, durationMs: Date.now() - started });
    };
    child.once('error', () => finish(null));
    child.once('close', finish);
  });
}
