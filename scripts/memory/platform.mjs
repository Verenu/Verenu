import { execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, readdirSync, readlinkSync } from 'node:fs';
import path from 'node:path';
import { createInterface } from 'node:readline';

export async function platformTools(folder, work, mark) {
  switch (process.platform) {
    case 'linux': return linux(mark);
    case 'win32': return windows(folder, work);
    case 'darwin': return macos(folder, work);
    default: throw new Error(`No memory measurement for ${process.platform}`);
  }
}

const quiet = { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] };
const kib = (text, key) => Number(new RegExp(`^${key}:\\s+(\\d+) kB$`, 'm').exec(text)?.[1] ?? 0) * 1024;

export function parseStat(text) {
  const end = text.lastIndexOf(')');
  const fields = text.slice(end + 2).split(' ');
  return { name: text.slice(text.indexOf('(') + 1, end), state: fields[0], parent: Number(fields[1]) };
}

export function familyOf(root, all) {
  const family = new Set([root]);
  for (let grown = true; grown;) {
    grown = false;
    for (const { pid, parent, marked } of all) {
      if (!family.has(pid) && (marked || family.has(parent))) { family.add(pid); grown = true; }
    }
  }
  return all.filter(({ pid, state }) => family.has(pid) && state !== 'Z');
}

/** The kernel cuts names after 15 characters. */
function fullName(pid, name) {
  if (name.length < 15) return name;
  try { return path.basename(readlinkSync(`/proc/${pid}/exe`)); } catch { return name; }
}

export const hasMark = (environment, mark) => environment.split('\0').includes(`VERENU_MEMORY_MARK=${mark}`);

function linux(mark) {
  const list = () => readdirSync('/proc').filter((name) => /^\d+$/.test(name)).flatMap((pid) => {
    try {
      const one = { pid: Number(pid), ...parseStat(readFileSync(`/proc/${pid}/stat`, 'utf8')) };
      let marked = false;
      try { marked = hasMark(readFileSync(`/proc/${pid}/environ`, 'utf8'), mark); } catch {}
      return [{ ...one, marked }];
    } catch { return []; }
  });
  const hyprland = () => JSON.parse(execFileSync('hyprctl', ['-j', 'clients'], quiet));
  const onHyprland = !!process.env.HYPRLAND_INSTANCE_SIGNATURE;
  const isPill = (title) => /pill/i.test(title);
  // X11 stand-in. `xdotool search` only lists windows that are mapped with --onlyvisible.
  const x11 = (root) => {
    try {
      return execFileSync('xdotool', ['search', '--onlyvisible', '--pid', String(root)], quiet).split('\n').filter(Boolean)
        .map((id) => ({ id, title: execFileSync('xdotool', ['getwindowname', id], quiet).trim() }))
        .filter(({ title }) => title);
    } catch { return []; }
  };
  const windows = (root) => onHyprland
    ? hyprland().filter((one) => one.pid === root && one.mapped).map((one) => ({ id: one.address, title: one.title || one.initialTitle }))
    : x11(root);
  const main = (root) => windows(root).find(({ title }) => !isPill(title));
  return {
    metric: 'PSS plus swapped PSS, from /proc/PID/smaps_rollup',
    environment: (home) => {
      const folders = { XDG_CONFIG_HOME: 'config', XDG_CACHE_HOME: 'cache', XDG_DATA_HOME: 'share', XDG_STATE_HOME: 'state' };
      return Object.fromEntries(Object.entries(folders).map(([key, name]) => {
        mkdirSync(path.join(home, name), { recursive: true });
        return [key, path.join(home, name)];
      }));
    },
    async processes(root) {
      return familyOf(root, list()).flatMap(({ pid, name }) => {
        try {
          const text = readFileSync(`/proc/${pid}/smaps_rollup`, 'utf8');
          return [{
            pid, name: pid === root ? 'Verenu' : fullName(pid, name), bytes: kib(text, 'Pss') + kib(text, 'SwapPss'),
            detail: { rss: kib(text, 'Rss'), anonymous: kib(text, 'Pss_Anon'), file: kib(text, 'Pss_File'), shmem: kib(text, 'Pss_Shmem'), swap: kib(text, 'SwapPss'), privateDirty: kib(text, 'Private_Dirty') },
          }];
        } catch { return []; }
      });
    },
    mainShown: (root) => !!main(root),
    pillShown: (root) => windows(root).some(({ title }) => isPill(title)),
    closeMain(root) {
      const window = main(root);
      if (!window) throw new Error('There is no main window to close');
      if (!onHyprland) return void execFileSync('xdotool', ['windowclose', window.id], quiet);
      try {
        if (execFileSync('hyprctl', ['dispatch', 'closewindow', `address:${window.id}`], quiet).trim() === 'ok') return;
      } catch { /* A Lua configuration takes Lua instead. */ }
      execFileSync('hyprctl', ['eval', `hl.dispatch(hl.dsp.window.close({window="address:${window.id}"}))`], quiet);
    },
    reopen: again,
    quit: (child) => child.kill('SIGTERM'),
    endRest() {
      for (const { pid, marked } of list()) { if (marked) { try { process.kill(pid, 'SIGKILL'); } catch {} } }
    },
  };
}

function again(app, env, cwd) {
  spawn(app, [], { env, cwd, stdio: 'ignore', detached: true }).unref();
}

function helper(command, args) {
  const child = spawn(command, args, { stdio: ['pipe', 'pipe', 'inherit'] });
  const waiting = [];
  createInterface({ input: child.stdout }).on('line', (line) => waiting.shift()?.resolve(line));
  child.on('exit', (code) => waiting.splice(0).forEach(({ reject }) => reject(new Error(`The helper ended with ${code}`))));
  const ask = (...words) => new Promise((resolve, reject) => {
    waiting.push({ resolve: (line) => {
      const answer = JSON.parse(line);
      if (answer?.error) reject(new Error(answer.error));
      else resolve(answer);
    }, reject });
    child.stdin.write(`${words.join(' ')}\n`);
  });
  return { ask, stop: () => child.stdin.end() };
}

async function windows(folder, work) {
  const { ask, stop } = helper('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', path.join(folder, 'windows.ps1')]);
  await ask('hello', work);
  return {
    metric: 'Resident memory with shared pages divided by the processes that share them (QueryWorkingSet)',
    environment: (home) => ({ WEBVIEW2_USER_DATA_FOLDER: path.join(home, 'webview') }),
    processes: (root) => ask('processes', root),
    mainShown: (root) => ask('shown', root),
    closeMain: (root) => ask('close', root),
    quit: (child) => child.kill(),
    endRest: () => ask('end'),
    dispose: stop,
  };
}

async function macos(folder, work) {
  const binary = path.join(work, 'memory-helper');
  if (!existsSync(binary)) execFileSync('swiftc', ['-O', path.join(folder, 'macos.swift'), '-o', binary], { stdio: 'inherit' });
  const { ask, stop } = helper(binary, []);
  await ask('hello');
  return {
    metric: 'Physical footprint, the Memory column of Activity Monitor (ri_phys_footprint)',
    environment: () => ({}),
    processes: (root) => ask('processes', root),
    mainShown: (root) => ask('shown', root),
    closeMain: (root) => ask('close', root),
    reopen: again,
    quit: (child) => child.kill('SIGTERM'),
    dispose: stop,
  };
}
