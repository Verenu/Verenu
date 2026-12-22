// Compares the allowlists in src-tauri/src/analytics.rs with docs/ANALYTICS.md.
// Run with --write to refresh the generated tables in the document.
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

const root = resolve(import.meta.dirname, '..');
const read = (path) => readFileSync(resolve(root, path), 'utf8');
const docPath = 'docs/ANALYTICS.md';
const production = read('src-tauri/src/analytics.rs').split('#[cfg(test)]\nmod tests')[0];
const transport = read('src-tauri/src/analytics/transport.rs').split('#[cfg(test)]\nmod tests')[0];

function fail(message) {
  console.error(`analytics contract: ${message}`);
  process.exit(1);
}

const literals = (text) => [...text.matchAll(/"([^"]+)"/g)].map((match) => match[1]);

function functionBody(name) {
  const start = production.indexOf(`fn ${name}(`);
  if (start === -1) fail(`${name} is missing from analytics.rs`);
  return production.slice(start, production.indexOf('\n}\n', start));
}

function eventProperties() {
  const body = functionBody('safe_properties');
  const table = body.slice(body.indexOf('match event {'), body.indexOf('_ => &[]'));
  const events = new Map();
  for (const [, names, properties] of table.matchAll(/((?:"\w+"\s*\|?\s*)+)=>\s*\{?\s*&\[([^\]]*)\]/g)) {
    for (const name of literals(names)) events.set(name, literals(properties));
  }
  return events;
}

function allowedValues(normalizer) {
  const macro = production.match(new RegExp(`category_allowlist! \\{ ${normalizer}, "([^"]+)";([^}]*)\\}`));
  if (macro) return [...literals(macro[2]), macro[1]];
  const body = functionBody(normalizer);
  const values = [...body.matchAll(/=> "([^"]+)"|\{\s*"([^"]+)"\s*\}/g)].map((match) => match[1] ?? match[2]);
  for (const [, next] of body.matchAll(/=?>?\s+(normalize_\w+)\(/g)) {
    if (next !== normalizer) values.push(...allowedValues(next));
  }
  return [...new Set(values)];
}

function propertyValues() {
  const body = functionBody('safe_value');
  const values = new Map();
  for (const [, names, normalizer] of body.matchAll(/^\s+((?:"\w+"\s*\|?\s*)+)=> (normalize_\w+)\(text\)/gm)) {
    values.set(literals(names).join(', '), allowedValues(normalizer));
  }
  values.set('error_code', allowedValues('normalize_error_code'));
  values.set('error_category', allowedValues('normalize_error_category'));
  values.set('error_callsite', allowedValues('normalize_error_callsite'));
  values.set('recovery_method', allowedValues('normalize_recovery_method'));
  return values;
}

const code = (values) => values.map((value) => `\`${value}\``).join(', ') || 'none';
const events = eventProperties();
const values = propertyValues();
if (events.size < 20 || values.size < 20) fail('could not read the allowlists in analytics.rs');

const tables = {
  properties: ['| Event | Properties |', '| --- | --- |', ...[...events].map(([event, properties]) => `| \`${event}\` | ${code(properties)} |`)],
  values: ['| Property | Values |', '| --- | --- |', ...[...values].map(([names, allowed]) => `| ${code(names.split(', '))} | ${code(allowed)} |`)],
};

let doc = read(docPath);
for (const [name, lines] of Object.entries(tables)) {
  const [open, close] = [`<!-- generated:${name} -->\n`, `\n<!-- /generated:${name} -->`];
  const [start, end] = [doc.indexOf(open), doc.indexOf(close)];
  if (start === -1 || end === -1) fail(`${docPath} has no generated ${name} table`);
  const expected = lines.join('\n');
  if (doc.slice(start + open.length, end) === expected) continue;
  if (!process.argv.includes('--write')) fail(`the ${name} table in ${docPath} is out of date; run node scripts/check-analytics-contract.mjs --write`);
  doc = doc.slice(0, start + open.length) + expected + doc.slice(end);
}
if (process.argv.includes('--write')) writeFileSync(resolve(root, docPath), doc);

// Every event needs a description, and every description needs an event.
const described = doc.slice(doc.indexOf('## Events'), doc.indexOf('## Properties'));
const documented = new Set([...described.matchAll(/^\| (.+?) \|/gm)].flatMap(([, cell]) => [...cell.matchAll(/`([\w$]+)`/g)].map((match) => match[1])));
documented.delete('$exception');
for (const event of events.keys()) if (!documented.has(event)) fail(`${event} has no description in ${docPath}`);
for (const event of documented) if (!events.has(event)) fail(`${docPath} describes ${event}, which the app never sends`);

const version = production.match(/SCHEMA_VERSION: u8 = (\d+)/)?.[1];
if (!doc.includes(`schema version ${version}`)) fail(`${docPath} does not name schema version ${version}`);

for (const control of ['"$ip"', '"$geoip_disable"', '"$process_person_profile"', 'create_new(true)']) {
  if (!production.includes(control)) fail(`analytics.rs lost a privacy control: ${control}`);
}
if (!transport.includes('network_permit()')) fail('delivery no longer checks consent');
for (const source of ['MachineGuid', 'ANDROID_ID', 'hostname', 'pairing_uuid']) {
  if (production.includes(source)) fail(`identity uses a device source: ${source}`);
}

// Only the Rust boundary may talk to PostHog.
const outside = [];
const walk = (directory, extension, skip = () => false) => {
  for (const entry of readdirSync(resolve(root, directory), { withFileTypes: true })) {
    const path = `${directory}/${entry.name}`;
    if (skip(path)) continue;
    if (entry.isDirectory()) walk(path, extension, skip);
    else if (path.endsWith(extension) && /com\.posthog|\bPostHog\.|posthog\.com|["']\/?capture\/["']/.test(read(path))) outside.push(path);
  }
};
walk('src-tauri/src', '.rs', (path) => path.startsWith('src-tauri/src/analytics'));
walk('src-tauri/android', '.kt');
walk('src', '.ts');
walk('src', '.svelte');
if (outside.length) fail(`PostHog is used outside src-tauri/src/analytics: ${outside.join(', ')}`);
if (/com\.posthog:/.test(read('scripts/android-sync.mjs'))) fail('android-sync adds the PostHog SDK');

console.log(`analytics contract ok: ${events.size} events, ${values.size} value lists`);
