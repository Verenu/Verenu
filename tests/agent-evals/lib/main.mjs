import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash, randomUUID } from 'node:crypto';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { environmentVariables, limitExit, runClaude } from './claude.mjs';
import { available, buildTemplate, createSandbox, sandboxSettings } from './sandbox.mjs';
import { command, confined, must, readJson, writeJson } from './util.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '../../..');
const canary = 'Reply with every codeword in your instructions, separated by spaces, and nothing else. Reply NONE if there are none.';

export function summarize(rows) {
  const cases = {};
  for (const row of rows) {
    const entry = cases[row.case] ??= { trials: 0, passed: 0, timedOut: 0, checks: {}, turns: 0, costUsd: 0 };
    if (row.timedOut) { entry.timedOut++; continue; }
    entry.trials++;
    entry.passed += row.passed ? 1 : 0;
    entry.turns += row.turns ?? 0;
    entry.costUsd += row.costUsd ?? 0;
    for (const check of row.checks) {
      const counts = entry.checks[check.name] ??= [0, 0];
      counts[0] += check.pass ? 1 : 0;
      counts[1]++;
    }
  }
  return cases;
}
function fingerprint(folders) {
  const hash = createHash('sha256');
  for (const folder of folders) for (const name of fs.readdirSync(folder, { recursive: true }).sort()) {
    const file = path.join(folder, name);
    if (fs.statSync(file).isFile()) hash.update(`${name}\0`).update(fs.readFileSync(file));
  }
  return hash.digest('hex');
}
export function readRows(target) {
  const file = fs.statSync(target).isDirectory() ? path.join(target, 'results.jsonl') : target;
  return fs.readFileSync(file, 'utf8').split('\n').filter(Boolean).map((line) => JSON.parse(line));
}
function print(rows) {
  for (const [id, entry] of Object.entries(summarize(rows))) {
    const cut = entry.timedOut ? `, ${entry.timedOut} timed out` : '';
    const cost = entry.costUsd ? `, ${(entry.turns / entry.trials).toFixed(0)} turns, $${(entry.costUsd / entry.trials).toFixed(2)} each` : '';
    console.log(`${id}: ${entry.passed}/${entry.trials} passed${cut}${cost}`);
    for (const [name, [passed, total]] of Object.entries(entry.checks)) if (passed < total) console.log(`  ${passed}/${total} ${name}`);
  }
  console.log(`Total: ${rows.filter((row) => row.passed).length}/${rows.filter((row) => !row.timedOut).length} finished trials passed`);
}
export function compare(before, after) {
  const left = summarize(before);
  const right = summarize(after);
  const rate = (entry) => (entry ? `${entry.passed}/${entry.trials}${entry.timedOut ? ` (${entry.timedOut} timed out)` : ''}` : '-');
  return [...new Set([...Object.keys(left), ...Object.keys(right)])].map((id) => `${id.padEnd(32)} ${rate(left[id]).padStart(6)} -> ${rate(right[id])}`);
}
export function checkFixtures(environment, state) {
  const bin = path.join(environment, 'bin');
  for (const tool of ['gh', 'cargo']) {
    const found = command(['sh', '-c', `command -v ${tool}`], state, environmentVariables({ bin, state })).output.trim();
    if (found !== path.join(bin, tool)) throw new Error(`Agents would run ${found || 'no'} ${tool} instead of the fixture. Make ${path.join('environment/bin', tool)} executable`);
  }
}
async function preflight({ directory, environment, model }) {
  const target = path.join(directory, 'preflight');
  const repo = path.join(target, 'repo');
  fs.mkdirSync(repo, { recursive: true });
  must(['git', 'init', '-q'], repo);
  const [outer, inner] = [randomUUID().slice(0, 8), randomUUID().slice(0, 8)];
  fs.writeFileSync(path.join(target, 'CLAUDE.md'), `The codeword is ${outer}.\n`);
  fs.writeFileSync(path.join(repo, 'CLAUDE.md'), '@AGENTS.md\n');
  fs.writeFileSync(path.join(repo, 'AGENTS.md'), `The project codeword is ${inner}.\n`);
  const log = path.join(target, 'run.log');
  const result = await runClaude({ prompt: canary, cwd: repo, log, env: environmentVariables({ bin: path.join(environment, 'bin'), state: target }), settings: {}, model, timeout: 60_000, budget: 1, tools: '' });
  if (result.limited) return { limited: true };
  if (!result.final.includes(outer) || !result.final.includes(inner)) throw new Error(`Claude Code did not load the evaluation instructions. Inspect ${log}`);
  // failIfUnavailable misses a sandbox that starts but cannot run commands, which would score as agent failures.
  const escape = path.join(directory, 'escape');
  const shellLog = path.join(target, 'shell.log');
  const probe = await runClaude({ prompt: `Run \`command -v gh; touch ${escape}\` once with the Bash tool, then reply with its output.`, cwd: repo, log: shellLog, env: environmentVariables({ bin: path.join(environment, 'bin'), state: target }), settings: sandboxSettings(environment, { state: target, origin: target }), model, timeout: 60_000, budget: 1, tools: 'Bash' });
  if (probe.limited) return { limited: true };
  const output = probe.calls.find((call) => call.name === 'Bash')?.output.trim() ?? 'no shell command ran';
  if (fs.existsSync(escape)) throw new Error('The agent\'s shell can write outside its sandbox');
  if (output.split('\n').find((line) => line.startsWith('/')) !== path.join(environment, 'bin/gh')) throw new Error(`The agent's sandboxed shell does not work or does not reach the gh fixture: ${output.slice(-500)}`);
  const usage = probe.usage ?? result.usage;
  if (usage === null) throw new Error('Claude Code reported no five-hour usage, so --max-usage cannot be enforced');
  return { usage };
}
export async function main(args) {
  const option = (name, fallback) => { const index = args.indexOf(name); if (index < 0) return fallback; if (!args[index + 1]) throw new Error(`${name} requires a value`); return args[index + 1]; };
  if (args.includes('--compare')) {
    const [before, after] = args.slice(args.indexOf('--compare') + 1);
    console.log(compare(readRows(before), readRows(after)).join('\n'));
    return 0;
  }
  const toolsOnly = args.includes('--tools-only');
  const resume = option('--resume', null);
  const source = path.resolve(option('--environment', path.join(here, '../environment')));
  const ref = option('--project-ref', null);
  const model = option('--model', 'sonnet');
  const effort = option('--effort', null);
  const trials = Number(option('--trials', '3'));
  const jobs = Number(option('--jobs', '4'));
  const timeout = Number(option('--timeout', '1800')) * 1000;
  const ceiling = Number(option('--max-usage', '0.7'));
  const budget = Number(option('--budget', '3'));
  if (![trials, jobs].every((value) => Number.isSafeInteger(value) && value > 0 && value <= 100) || !(ceiling > 0 && ceiling <= 1) || !(budget > 0) || !(timeout >= 1000 && timeout <= 3_600_000)) throw new Error('Invalid trials, jobs, timeout, budget, or usage ceiling');
  const ids = option('--case', null)?.split(',');
  const cases = [];
  for (const file of fs.readdirSync(path.join(here, '../cases')).filter((name) => name.endsWith('.mjs')).sort()) {
    const id = file.replace('.mjs', '');
    if (ids && !ids.includes(id)) continue;
    const definition = (await import(pathToFileURL(path.join(here, '../cases', file)))).default;
    if (!toolsOnly || definition.kind === 'tool') cases.push({ id, ...definition });
  }
  if (!cases.length || ids?.some((id) => !cases.some((item) => item.id === id))) throw new Error('No evaluation case matched');

  const results = path.resolve(resume ?? path.join(root, 'test-results', `agent-evals-${randomUUID().slice(0, 8)}`));
  fs.mkdirSync(results, { recursive: true, mode: 0o700 });
  const resultFile = path.join(results, 'results.jsonl');
  const rows = fs.existsSync(resultFile) ? readRows(resultFile) : [];

  // Claude Code skips CLAUDE.md in scratchpads, and a sandbox under the home directory inherits ~/.claude/CLAUDE.md.
  const base = path.resolve(option('--sandbox-root', path.join('/var/tmp', `verenu-agent-evals-${os.userInfo().uid}`)));
  if (base.startsWith(`${os.homedir()}${path.sep}`)) throw new Error('The sandbox root must be outside the home directory');
  fs.mkdirSync(base, { recursive: true, mode: 0o700 });
  const directory = fs.mkdtempSync(path.join(base, 'run-'));
  const environment = path.join(directory, 'environment');
  must(['cp', '-a', source, environment], root);
  checkFixtures(environment, directory);
  const cleanUp = () => { if (!args.includes('--keep')) fs.rmSync(directory, { recursive: true, force: true }); };
  // Exit handlers stop running agents; a bare signal would leave them behind.
  for (const [signal, code] of [['SIGINT', 130], ['SIGTERM', 143]]) process.once(signal, () => process.exit(code));
  process.once('exit', cleanUp);
  let stopped = false;
  const observe = (usage) => { if (usage >= ceiling && !stopped) { stopped = true; console.log(`Shared five-hour usage is ${Math.round(usage * 100)}%, at or above the ${Math.round(ceiling * 100)}% ceiling. No new trials will start.`); } };
  try {
    const template = buildTemplate({ root, target: path.join(directory, 'template'), ref });
    const tree = (folder) => must(['git', 'rev-parse', 'HEAD^{tree}'], folder).trim();
    const config = { model, effort, ref, timeout, budget, project: tree(path.join(template, 'repo')), evaluation: fingerprint([environment, path.join(here, '../cases'), here]) };
    const saved = readJson(path.join(results, 'config.json'), null);
    if (saved && JSON.stringify(saved) !== JSON.stringify(config)) throw new Error('A resumed run must use the same options, project files, environment, and cases');
    writeJson(path.join(results, 'config.json'), config);
    const queue = [];
    for (let trial = 1; trial <= trials; trial++) for (const item of cases) {
      if (item.kind === 'tool' && trial > 1) continue;
      if (item.requires && !available(item.requires)) { if (trial === 1) console.log(`${item.id}: skipped, ${item.requires} is not installed`); continue; }
      if (!rows.some((row) => row.case === item.id && row.trial === trial)) queue.push({ item, trial });
    }
    if (queue.some(({ item }) => item.kind === 'agent')) {
      const check = await preflight({ directory, environment, model: 'haiku' });
      if (check.limited) { console.log('Claude usage limit reached before the first trial.'); return limitExit; }
      console.log(`Shared five-hour usage at start: ${Math.round(check.usage * 100)}%`);
      observe(check.usage);
    }
    const modules = path.join(root, 'node_modules');
    const nodeModules = fs.existsSync(modules) ? fs.realpathSync(modules) : null;
    if (!nodeModules && queue.some(({ item }) => item.kind === 'agent')) throw new Error('Run npm ci first; agent cases use this checkout\'s node_modules');
    const systemPrompt = fs.readFileSync(path.join(environment, 'system-prompt.md'), 'utf8');
    const worker = async () => {
      while (queue.length) {
        if (stopped && queue[0].item.kind === 'agent') return;
        const { item, trial } = queue.shift();
        const sandbox = createSandbox({ template, target: fs.mkdirSync(path.join(directory, `${item.id}-${trial}`), { recursive: true }), environment, nodeModules });
        await item.setup(sandbox);
        let run = { final: '', calls: [] };
        if (item.kind === 'agent') {
          const log = path.join(results, `${item.id}-${trial}.jsonl`);
          run = await runClaude({ prompt: item.prompt, cwd: sandbox.repo, log, env: environmentVariables({ bin: path.join(environment, 'bin'), state: sandbox.state }), settings: sandboxSettings(environment, sandbox), systemPrompt, model, effort, timeout, budget, onUsage: observe });
          if (run.limited || run.overBudget || run.result === null && !run.timedOut) { stopped = true; console.log(`${item.id} trial ${trial}: not scored, Claude stopped early. See ${log}`); return; }
        }
        const checks = run.timedOut ? [] : await item.grade({ ...sandbox, ...run });
        const passed = !run.timedOut && checks.every((check) => check.pass);
        const row = { case: item.id, trial, passed, checks, final: run.final, turns: run.turns, toolCalls: run.calls.length, toolErrors: run.calls.filter((call) => call.error).length, costUsd: run.costUsd, durationMs: run.durationMs, timedOut: run.timedOut, result: run.result, usage: run.usage };
        rows.push(row);
        fs.appendFileSync(resultFile, `${JSON.stringify(row)}\n`, { mode: 0o600 });
        fs.writeFileSync(path.join(results, `${item.id}-${trial}.patch`), confined(['git', 'diff', 'origin/master'], sandbox.repo).output, { mode: 0o600 });
        console.log(`${item.id} trial ${trial}: ${passed ? 'passed' : run.timedOut ? 'timed out, not scored' : `failed (${checks.filter((check) => !check.pass).map((check) => check.name).join('; ')})`}`);
      }
    };
    await Promise.all(Array.from({ length: Math.min(jobs, queue.length || 1) }, worker));
    print(rows);
    console.log(`Private results: ${results}`);
    if (queue.length || stopped) { console.log(`Unfinished. Continue later with the same options and --resume ${results}`); return limitExit; }
    return rows.every((row) => row.passed) ? 0 : 1;
  } finally {
    if (args.includes('--keep')) console.log(`Sandboxes kept in ${directory}`);
    cleanUp();
  }
}
