#!/usr/bin/env node
// Decides which PR Checks jobs a pull request needs, and checks that every
// skipped job was skipped by that decision.
//
//   node scripts/ci/pr-plan.mjs plan   write the plan to $GITHUB_OUTPUT
//   node scripts/ci/pr-plan.mjs gate   fail unless each job in $NEEDS passed or was skipped on purpose
//   ... | node scripts/ci/pr-plan.mjs explain   print the plan for file names on stdin
//
// A file no rule recognizes runs everything. Pushes to master always run everything.
import fs from 'node:fs';
import { execFileSync } from 'node:child_process';
import { pathToFileURL } from 'node:url';

// Jobs with rows run one runner per row. The rest are on or off.
export const matrices = {
  'rust-partitions': [
    { os: 'windows-latest', check: 'clippy' },
    { os: 'windows-latest', check: 'test' },
    { os: 'windows-latest', check: 'dev-session' },
    // GitHub runs at most five Macs at once for the whole organization, so
    // one Mac does all three and the native WebView test, and compiles
    // shared dependencies once.
    { os: 'macos-latest', check: 'all' },
  ],
  'fast-partitions': [
    { label: 'preflight-contract', suites: 'preflight,contract', 'rust-cache': 'fast-rust' },
    { label: 'unit-frontend', suites: 'unit,frontend' },
    { label: 'rust', suites: 'rust', 'rust-cache': 'fast-rust' },
    { label: 'ui', suites: 'ui' },
    { label: 'accessibility-state', suites: 'accessibility,state' },
    { label: 'performance', suites: 'performance' },
  ],
  // macOS runs this test in the Rust and native checks job.
  native: [{ os: 'windows-latest' }, { os: 'ubuntu-latest' }],
};
export const switches = ['triage-cli', 'frontend', 'dependency-audits', 'linux-regressions', 'session-backend', 'owned-sessions', 'android', 'linux-arm64'];

const rowName = { 'rust-partitions': row => row.os.split('-')[0], 'fast-partitions': row => row.label, native: row => row.os.split('-')[0] };
const everything = [...switches, ...Object.entries(matrices).flatMap(([job, rows]) => rows.map(row => `${job}:${rowName[job](row)}`))];

const sessions = ['session-backend', 'owned-sessions'];
const unit = ['fast-partitions:unit-frontend'];
const contract = ['fast-partitions:preflight-contract'];
const renderer = ['fast-partitions:ui', 'fast-partitions:accessibility-state', 'fast-partitions:performance'];
const windows = ['rust-partitions:windows', 'native:windows'];
const mac = ['rust-partitions:macos'];
const linux = ['fast-partitions:rust', 'linux-regressions', 'native:ubuntu', ...sessions];

// Every area also gets the jobs that always run: No large files and Workflow
// and test infrastructure, which includes the analytics document contract.
export const areas = {
  docs: [],
  frontend: ['frontend', ...unit, ...contract, ...renderer, ...sessions, 'native:ubuntu'],
  // Linux x64 runs the same Rust tests as ARM64, so only code that depends on
  // the processor also needs the ARM64 runner.
  rust: ['triage-cli', ...unit, ...contract, ...linux, ...windows, ...mac, 'android'],
  arm64: ['linux-arm64'],
  'linux-only Rust': [...unit, ...contract, ...linux, 'linux-arm64'],
  'windows-only Rust': [...unit, ...windows],
  'macos-only Rust': [...unit, ...mac],
  // A Rust test embeds one Kotlin file.
  android: [...unit, 'fast-partitions:rust', 'android'],
  'agent skills': [...unit, 'fast-partitions:rust'],
  'triage CLI': [...unit, 'triage-cli'],
  'renderer tests': [...unit, ...contract, ...renderer],
  'session tests': [...unit, ...sessions],
  'tooling tests': unit,
  shared: everything,
};

// Files whose module declaration limits them to one platform. A test compares
// this list with the #[cfg] attributes. Names mislead: hyprland.rs and
// linux_proc.rs compile everywhere.
export const platformFiles = {
  linux: ['app_tray/linux.rs', 'core/atspi.rs', 'core/hotkey/linux.rs', 'core/injection/linux.rs', 'media/pipewire_echo.rs', 'system/linux_titlebar.rs', 'system/linux_updater.rs', 'system/linux_webview.rs', 'system/media_control_linux.rs', 'system/output_duck.rs'],
  windows: ['core/hotkey/win.rs', 'core/injection/windows.rs', 'system/windows_titlebar.rs'],
  macos: ['core/context_probe_macos.rs', 'core/hotkey/mac.rs', 'core/injection/macos.rs', 'local_stt/apple.rs', 'local_stt/fluid.rs', 'system/mac_app.rs'],
};
const platformOf = new Map(Object.entries(platformFiles).flatMap(([platform, files]) => files.map(file => [`src-tauri/src/${file}`, platform])));

// First match wins, so list exceptions before the general rule.
const rules = [
  [/^(package(-lock)?\.json|\.cargo\/|\.github\/(workflows|actions)\/|scripts\/ci\/)/, ['shared']],
  [/^(docs\/|licenses\/|installers\/|\.github\/(ISSUE_TEMPLATE\/|pull_request_template\.md$)|Agent-Skills\/([^/]+\.md$|verify-work\/)|(README|CHANGELOG|DESIGN|AGENTS|CLAUDE)\.md$|LICENSE$|[^/]+\.png$)/, ['docs']],
  [/^Agent-Skills\/verenu-(install|control)\//, ['agent skills']],
  [/^packages\/verenu-cli\//, ['triage CLI']],
  // The Rust tests compare the native pill's icons with these.
  [/^src\/lib\/icons\.ts$/, ['rust', 'frontend']],
  [/^(src\/|index\.html$|pill\.html$|(vite|svelte)\.config\.|tsconfig(\.node)?\.json$)/, ['frontend']],
  [/^src-tauri\/icons\//, ['rust', 'frontend']],
  [/^src-tauri\/android\//, ['android']],
  [/^src-tauri\/src\/local_(stt|llm)\//, ['rust', 'arm64']],
  [/^src-tauri\/src\/(lib|api\/updater|media\/nvidia_reuse|system\/(mod|lazy_webkit|platform))\.rs$/, ['rust', 'arm64']],
  [/^(src-tauri\/(src|testdata|examples)\/|resources\/|tests\/fixtures\/)/, ['rust']],
  [/^tests\/(browser|dev-session)\//, ['session tests']],
  [/^tests\/(integration|smoke|baselines)\//, ['renderer tests']],
  [/^(tests\/(ci|verification|agent-evals)\/|tests\/test_onepyfone\.py$|scripts\/(agent-evals|check-analytics-contract)\.mjs$)/, ['tooling tests']],
];

export function areasOf(file) {
  const platform = platformOf.get(file);
  if (platform) return [`${platform}-only Rust`];
  return rules.find(([pattern]) => pattern.test(file))?.[1] ?? ['shared'];
}

export function plan(files) {
  // No file list means we cannot tell.
  const found = files?.length ? new Set(files.flatMap(areasOf)) : new Set(['shared']);
  const wanted = new Set([...found].flatMap(area => areas[area]));
  const matrix = Object.fromEntries(Object.entries(matrices).map(([job, rows]) => [job, rows.filter(row => wanted.has(`${job}:${rowName[job](row)}`))]));
  const run = {
    ...Object.fromEntries(switches.map(job => [job, wanted.has(job)])),
    ...Object.fromEntries(Object.entries(matrix).map(([job, rows]) => [job, rows.length > 0])),
  };
  return { areas: [...found].sort(), run, matrix };
}

// Problems that must block a merge. `needs` is GitHub's needs context.
export function gateProblems(needs) {
  if (needs.changes?.result !== 'success') return [`changes: ${needs.changes?.result ?? 'missing'}`];
  let run;
  try { run = JSON.parse(needs.changes.outputs.plan).run; } catch { /* reported below */ }
  if (!run) return ['changes: no readable plan'];
  return Object.entries(needs).filter(([job, { result }]) => job !== 'changes' && result !== 'success' && !(result === 'skipped' && run[job] === false))
    .map(([job, { result }]) => `${job}: ${result}`);
}

function changedFiles() {
  // GitHub checks out a merge of the pull request into its base, so the first
  // parent is the base. --no-renames lists both the old and the new name.
  const git = args => execFileSync('git', args, { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  if (git(['rev-list', '--parents', '-n', '1', 'HEAD']).trim().split(' ').length !== 3) return null;
  return git(['diff', '--name-only', '--no-renames', '-z', 'HEAD^1', 'HEAD']).split('\0').filter(Boolean);
}

function describe(result) {
  const skipped = [...new Set(everything)].filter(name => {
    const [job, row] = name.split(':');
    return row ? !result.matrix[job].some(item => rowName[job](item) === row) : !result.run[job];
  });
  return `Areas: ${result.areas.join(', ')}\nSkipped: ${skipped.join(', ') || 'nothing'}`;
}

function main(command) {
  if (command === 'plan') {
    const result = plan(process.env.GITHUB_EVENT_NAME === 'pull_request' ? changedFiles() : null);
    console.log(describe(result));
    fs.appendFileSync(process.env.GITHUB_OUTPUT, `plan=${JSON.stringify(result)}\n`);
  } else if (command === 'gate') {
    const problems = gateProblems(JSON.parse(process.env.NEEDS));
    if (problems.length) { console.error(problems.join('\n')); process.exitCode = 1; }
  } else if (command === 'explain') {
    console.log(describe(plan(fs.readFileSync(0, 'utf8').split('\n').filter(Boolean))));
  } else throw new Error('Use: pr-plan.mjs plan | gate | explain');
}
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main(process.argv[2]);
