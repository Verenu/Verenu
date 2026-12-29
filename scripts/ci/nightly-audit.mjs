// Audits the nightly's npm and Rust dependencies. An advisory that also applies to
// the last published nightly is a warning: the same dependency is already installed,
// so holding this build back protects nobody. PR Checks still fails on it until it
// is fixed. An advisory that this nightly would add stops the release.
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const SEVERE = ['moderate', 'high', 'critical'];

export function rustAdvisories(report) {
  if (!Array.isArray(report?.vulnerabilities?.list)) throw new Error('cargo audit gave no vulnerability list');
  return report.vulnerabilities.list.map(({ advisory, package: found }) => ({ id: advisory.id, name: found.name, title: advisory.title }));
}

export function npmAdvisories(report) {
  if (!report?.vulnerabilities || report.error) throw new Error('npm audit gave no vulnerability list');
  const found = new Map();
  for (const { via } of Object.values(report.vulnerabilities)) {
    for (const cause of via) {
      // A string names another vulnerable package, which has its own entry.
      if (typeof cause === 'string' || !SEVERE.includes(cause.severity)) continue;
      found.set(`${cause.url} ${cause.name}`, { id: cause.url.split('/').at(-1), name: cause.name, title: cause.title });
    }
  }
  return [...found.values()];
}

export function compareAdvisories(current, shipped) {
  const known = new Set(shipped.map(({ id, name }) => `${id} ${name}`));
  const isKnown = ({ id, name }) => known.has(`${id} ${name}`);
  return { added: current.filter(item => !isKnown(item)), known: current.filter(isKnown) };
}

function auditJson(command, args, cwd) {
  // Both tools exit with an error when they find something.
  const result = spawnSync(command, args, { cwd, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, timeout: 300_000 });
  try { return JSON.parse(result.stdout); }
  catch { throw new Error(`${command} ${args.join(' ')} gave no report: ${(result.error?.message ?? result.stderr).trim().slice(-500)}`); }
}

const audits = [
  { files: ['package.json', 'package-lock.json'], read: cwd => npmAdvisories(auditJson('npm', ['audit', '--package-lock-only', '--omit=dev', '--json'], cwd)) },
  { files: ['src-tauri/Cargo.lock'], read: cwd => rustAdvisories(auditJson('cargo', ['audit', '--json', '--file', 'src-tauri/Cargo.lock'], cwd)) },
];

function shippedCopy(ref, files) {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'verenu-shipped-'));
  for (const file of files) {
    fs.mkdirSync(path.dirname(path.join(directory, file)), { recursive: true });
    fs.writeFileSync(path.join(directory, file), execFileSync('git', ['show', `${ref}:${file}`], { maxBuffer: 64 * 1024 * 1024 }));
  }
  return directory;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const shippedRef = process.env.SHIPPED_REF;
  for (const { files, read } of audits) {
    const current = read(process.cwd());
    const { added, known } = compareAdvisories(current, current.length && shippedRef ? read(shippedCopy(shippedRef, files)) : []);
    for (const { id, name, title } of known) console.log(`::warning title=${id}::${name}: ${title}. The last nightly has it too, so this one may go out.`);
    for (const { id, name, title } of added) console.log(`::error title=${id}::Blocking advisory ${id} in ${name}: ${title}`);
    if (added.length) process.exitCode = 1;
    console.log(`${files.at(-1)}: ${added.length} new, ${known.length} already shipped.`);
  }
}
