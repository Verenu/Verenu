#!/usr/bin/env node
// Writes src-tauri/linux/first-code.txt: the functions Verenu runs in the tray and while
// dictating. The Linux release puts them next to each other, so the other 25 MB of code
// never have to be read from disk or stay in memory. docs/MEMORY.md explains when to run it.
//
//   node scripts/first-code.mjs prepare APP FOLDER     APP: a release build with symbols
//   node scripts/first-code.mjs write APP TRACE...     one or more traces of that build
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const target = join(here, "../src-tauri/linux/first-code.txt");

/** Address to names, for every function in the program. */
export function functions(table) {
  const found = new Map();
  for (const line of table.split("\n")) {
    const [, address, size, type, , , section, name] = line.trim().split(/\s+/);
    if (type !== "FUNC" || !/^\d+$/.test(section) || Number(size) === 0) continue;
    const at = parseInt(address, 16);
    found.set(at, [...(found.get(at) ?? []), name.split("@")[0]]);
  }
  return found;
}

/** A name without the parts that change when a dependency or the compiler does. */
export function pattern(name) {
  if (!name.startsWith("_R")) return name;
  return name
    .replace(/Cs[0-9A-Za-z]*_(?=\d)/g, "Cs*_")
    .replace(/B[0-9A-Za-z]{1,3}_/g, "B*_")
    .replace(/\*[_*]*\*/g, "*");
}

function symbols(app) {
  return functions(execFileSync("readelf", ["-sW", app], { encoding: "utf8", maxBuffer: 2 ** 30 }));
}

function prepare(app, folder) {
  mkdirSync(folder, { recursive: true });
  const list = join(resolve(folder), "functions.bin");
  const tracer = join(resolve(folder), "trace.so");
  writeFileSync(list, Uint32Array.from([...symbols(app).keys()].sort((a, b) => a - b)));
  execFileSync("cc", ["-O2", "-shared", "-fPIC", "-o", tracer, join(here, "first-code-trace.c")], { stdio: "inherit" });
  console.log(`Start Verenu with:
  FIRST_CODE_NEXT=1 FIRST_CODE_LIST=${list} FIRST_CODE_OUT=${join(resolve(folder), "ran")} LD_PRELOAD=${tracer} ${app}
Close its window, wait until it has restarted into the tray, dictate a few times, wait half a minute, then:
  kill -USR1 <process number>
  node scripts/first-code.mjs write ${app} ${join(resolve(folder), "ran")}.<process number>`);
}

function write(app, traces) {
  const known = symbols(app);
  const names = new Set();
  for (const trace of traces) {
    const bytes = readFileSync(trace);
    for (let at = 0; at + 4 <= bytes.length; at += 4) {
      for (const name of known.get(bytes.readUInt32LE(at)) ?? []) names.add(pattern(name));
    }
  }
  if (names.size < 1000) throw new Error(`Only ${names.size} functions ran. The trace does not belong to this build.`);
  writeFileSync(target, `${[...names].join("\n")}\n`);
  console.log(`${names.size} functions in ${target}`);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [command, app, ...rest] = process.argv.slice(2);
  if (command === "prepare" && app && rest.length === 1) prepare(resolve(app), rest[0]);
  else if (command === "write" && app && rest.length) write(resolve(app), rest);
  else {
    console.error("Usage: first-code.mjs prepare APP FOLDER | write APP TRACE...");
    process.exitCode = 2;
  }
}
