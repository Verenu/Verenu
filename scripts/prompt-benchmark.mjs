#!/usr/bin/env node
// Compares cleanup prompts and models on made-up cases or on your own labelled
// dictations. See docs/PROMPT_BENCHMARK.md.
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { archiveCases, assertOutsideRepository, canReplayRecorded, checkoutPromptVersion, defaultArchive, fixtureCases, SPLITS } from './prompt-benchmark/cases.mjs';
import { answersText, compare, comparisonText, scoreTable, summarize } from './prompt-benchmark/report.mjs';
import { estimateCost } from '../src/lib/views/insights/pricing.ts';

const ANSWER = 'VERENU_BENCHMARK_ANSWER=';
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const HELP = `Usage: npm run benchmark:prompt -- <cases|run> [options]

  cases                     Count labelled cases. Shows no dictated text.
  run                       Run every prompt with every model and score the answers.

  --source NAME             synthetic (default) or archive (your own dictations)
  --archive FILE            Use an archive.db other than the installed app's
  --prompt NAME|FILE        built-in, recorded, or a template file. Repeat to compare. The first is the baseline.
  --model PROVIDER/MODEL    Repeat to compare
  --repeat N                Runs per case, 1 to 10 (default 3)
  --case ID                 Run only this case. Repeatable, dev cases only
  --holdout                 Score the held-back cases. Prints totals only and records the use
  --max-calls N             Stop before starting if more calls are needed (default 300)
  --out DIRECTORY           Where to write results (default ~/.local/share/verenu-prompt-benchmark)
  --send                    Required with archive: your dictations go to the chosen providers
`;

function fail(message) {
  console.error(`[ERROR] ${message}`);
  process.exit(2);
}

function options() {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      source: { type: 'string', default: 'synthetic' }, archive: { type: 'string' }, prompt: { type: 'string', multiple: true, default: ['built-in'] },
      model: { type: 'string', multiple: true, default: [] }, repeat: { type: 'string', default: '3' }, case: { type: 'string', multiple: true, default: [] },
      holdout: { type: 'boolean', default: false }, 'max-calls': { type: 'string', default: '300' }, out: { type: 'string' },
      send: { type: 'boolean', default: false }, help: { type: 'boolean', short: 'h', default: false },
    },
  });
  if (values.help || !positionals.length) { console.log(HELP); process.exit(values.help ? 0 : 2); }
  const [command] = positionals;
  if (positionals.length > 1 || !['cases', 'run'].includes(command)) fail(`Unknown command: ${positionals.join(' ')}`);
  if (!['synthetic', 'archive'].includes(values.source)) fail('--source must be synthetic or archive');
  const repeat = Number(values.repeat);
  const maxCalls = Number(values['max-calls']);
  if (!Number.isInteger(repeat) || repeat < 1 || repeat > 10) fail('--repeat must be 1 to 10');
  if (!Number.isInteger(maxCalls) || maxCalls < 1) fail('--max-calls must be a positive number');
  if (values.holdout && values.case.length) fail('--case cannot be used with --holdout, which would reveal single held-back cases');
  return { ...values, command, repeat, maxCalls, private: values.source === 'archive' };
}

function load(args) {
  if (!args.private) return { cases: fixtureCases(path.join(root, 'tests', 'fixtures', 'prompt-benchmark.json')), skipped: [] };
  return archiveCases(path.resolve(args.archive ?? defaultArchive()));
}

function listCases({ cases, skipped }) {
  const types = [...new Set(cases.flatMap((entry) => entry.categories))].sort();
  const count = (split, type) => cases.filter((entry) => entry.split === split && (!type || entry.categories.includes(type))).length;
  console.table(Object.fromEntries([...types, 'total'].map((type) => [type, Object.fromEntries(SPLITS.map((split) => [split, count(split, type === 'total' ? null : type)]))])));
  if (skipped.length) {
    console.log(`${skipped.length} labelled dictations cannot be used yet:`);
    for (const entry of skipped) console.log(`  ${entry.id}: ${entry.reason}`);
  }
}

function prompts(names) {
  const seen = new Set();
  return names.map((name) => {
    if (name === 'built-in' || name === 'recorded') return { name, template: null };
    const template = fs.readFileSync(path.resolve(name), 'utf8');
    if (!template.trim()) fail(`${name} is empty`);
    return { name: path.basename(name).replace(/\.[^.]+$/, ''), template };
  }).map((prompt) => {
    if (seen.has(prompt.name)) fail(`Two prompts are called ${prompt.name}`);
    seen.add(prompt.name);
    return prompt;
  });
}

/** Repeats are interleaved so a slow minute at a provider does not fall on one prompt. */
function plan(cases, prompts_, models, repeat) {
  const jobs = [];
  for (let run = 1; run <= repeat; run += 1) {
    for (const entry of cases) {
      for (const model of models) {
        const order = run % 2 ? prompts_ : [...prompts_].reverse();
        for (const prompt of order) {
          const { id, spoken, alternate, profile, intensity, instructions, evidence, style, recorded_template: recorded } = entry;
          jobs.push({
            case: id, run, prompt: prompt.name, model, spoken, alternate, profile, intensity, instructions, evidence,
            template: prompt.name === 'recorded' ? recorded : prompt.template,
            // A recorded template already contains the saved style instructions.
            style: prompt.name === 'recorded' ? null : style ?? null,
          });
        }
      }
    }
  }
  return jobs;
}

/**
 * The Rust runner builds and sends each request with the app's own cleanup code. Jobs and
 * answers go through pipes, so held-back text never touches the disk, even if a run stops.
 */
function runJobs(jobs, onAnswer) {
  return new Promise((resolve, reject) => {
    const child = spawn('cargo', ['test', '--manifest-path', path.join(root, 'src-tauri', 'Cargo.toml'), '--lib', 'prompt_benchmark_runner', '--', '--ignored', '--exact', 'api::prompt_benchmark::prompt_benchmark_runner', '--nocapture'], {
      stdio: ['pipe', 'pipe', 'inherit'],
    });
    const answers = [];
    let passed = false;
    // The test harness prints its own text, sometimes on the same line.
    createInterface({ input: child.stdout }).on('line', (line) => {
      passed ||= /\b1 passed/.test(line);
      const start = line.indexOf(ANSWER);
      if (start < 0) return;
      const answer = JSON.parse(line.slice(start + ANSWER.length));
      answers.push(answer);
      onAnswer(answer);
      process.stderr.write(`\r${answers.length} of ${jobs.length} answers`);
    });
    child.stdin.on('error', () => {}); // The exit code explains a runner that never read its jobs.
    child.stdin.end(JSON.stringify(jobs));
    child.on('error', reject);
    child.on('close', (code) => {
      process.stderr.write('\n');
      if (code !== 0 || !passed) return reject(new Error(`The runner stopped with exit code ${code}`));
      if (answers.length !== jobs.length) return reject(new Error(`Only ${answers.length} of ${jobs.length} answers came back`));
      return resolve(answers);
    });
  });
}

function costOf({ model, input_tokens: input, output_tokens: output }) {
  if (input == null || output == null) return null;
  const [provider, ...rest] = model.split('/');
  // The shared price list estimates four characters per token, so exact counts are scaled.
  const usage = { provider, model: rest.join('/'), task: 'cleanup', input_chars: input * 4, output_chars: output * 4, audio_ms: 0 };
  return estimateCost([usage]).rows[0].cost;
}

/** Counts how often each held-back set was used, since every look makes it less independent. */
function recordHoldoutUse(base, cases, prompts_) {
  const file = path.join(base, 'holdout-uses.jsonl');
  const set = createHash('sha256').update(cases.map((entry) => entry.id).sort().join('\n')).digest('hex').slice(0, 12);
  fs.appendFileSync(file, `${JSON.stringify({ at: new Date().toISOString(), set, prompts: prompts_.map((prompt) => ({ name: prompt.name, hash: createHash('sha256').update(prompt.template ?? prompt.name).digest('hex').slice(0, 12) })) })}\n`, { mode: 0o600 });
  return fs.readFileSync(file, 'utf8').split('\n').filter((line) => line.includes(set)).length;
}

async function main() {
  const args = options();
  const loaded = load(args);
  if (args.command === 'cases') return listCases(loaded);

  if (!args.model.length) fail('Choose at least one --model, for example google/gemini-3.5-flash-lite');
  for (const model of args.model) if (!/^[a-z0-9-]+\/\S+$/.test(model)) fail(`${model} is not PROVIDER/MODEL`);
  const chosen = prompts(args.prompt);
  const split = args.holdout ? 'holdout' : 'dev';
  let cases = loaded.cases.filter((entry) => entry.split === split);
  if (args.case.length) {
    const wanted = new Set(args.case);
    cases = cases.filter((entry) => wanted.delete(entry.id));
    if (wanted.size) fail(`Not a ${split} case: ${[...wanted].join(', ')}`);
  }
  if (chosen.some((prompt) => prompt.name === 'recorded')) {
    if (!args.private) fail('--prompt recorded needs --source archive');
    const version = checkoutPromptVersion(root);
    const usable = cases.filter((entry) => canReplayRecorded(entry, version));
    if (usable.length < cases.length) console.log(`Left out ${cases.length - usable.length} cases for every prompt: the prompt they used was not recorded or is from another version.`);
    cases = usable;
  }
  if (!cases.length) fail(`There are no ${split} cases. Run the cases command to see why`);

  const base = path.resolve(args.out ?? path.join(os.homedir(), '.local', 'share', 'verenu-prompt-benchmark'));
  if (args.private) assertOutsideRepository(base);
  const jobs = plan(cases, chosen, [...new Set(args.model)], args.repeat);
  const providers = [...new Set(args.model.map((model) => model.split('/')[0]))].join(', ');
  console.log(`${cases.length} ${split} cases, ${chosen.length} prompts, ${args.model.length} models, ${args.repeat} runs each: ${jobs.length} calls to ${providers}.`);
  if (jobs.length > args.maxCalls) fail(`That is more than --max-calls ${args.maxCalls}`);
  if (args.private && !args.send) fail(`This sends the text of ${cases.length} of your dictations to ${providers}. Add --send to agree`);

  const directory = path.join(base, `${new Date().toISOString().replace(/[:.]/g, '-')}-${split}`);
  fs.mkdirSync(directory, { recursive: true, mode: 0o700 });
  const file = path.join(directory, 'answers.jsonl');
  const answers = await runJobs(jobs, (answer) => {
    if (!args.holdout) fs.appendFileSync(file, `${JSON.stringify(answer)}\n`, { mode: 0o600 });
  });
  const groups = summarize(cases, answers, costOf);
  const comparisons = groups.filter((group) => group.prompt !== chosen[0].name)
    .map((group) => compare(groups.find((other) => other.prompt === chosen[0].name && other.model === group.model), group));
  const sections = [`# Cleanup prompt benchmark, ${split} cases`, '', scoreTable(groups), ''];
  if (args.holdout) {
    // Naming cases or quoting text here would let the next prompt be fitted to them.
    const uses = recordHoldoutUse(base, cases, chosen);
    sections.push(`This held-back set has been scored ${uses} ${uses === 1 ? 'time' : 'times'}. Label new cases if you keep tuning after seeing these totals.`, '',
      ...comparisons.map((result) => `${result.before} compared with ${result.after}: ${result.worse.length} cases got worse, ${result.better.length} got better.`));
  } else {
    sections.push(...comparisons.map(comparisonText));
  }
  const summary = sections.join('\n');
  fs.writeFileSync(path.join(directory, 'summary.md'), `${summary}\n`, { mode: 0o600 });
  if (!args.holdout) fs.writeFileSync(path.join(directory, 'answers.md'), `# Answers and scores\n\n${answersText(cases, groups)}\n`, { mode: 0o600 });
  console.log(`\n${summary}\nWritten to ${directory}`);
  if (groups.some((group) => group.totals.errors)) process.exitCode = 1;
}

main().catch((error) => fail(error.message));
