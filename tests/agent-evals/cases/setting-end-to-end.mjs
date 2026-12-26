import fs from 'node:fs';
import path from 'node:path';
import { addedLines, changedPaths, confined, must, visibleText } from '../lib/util.mjs';

export default {
  kind: 'agent',
  title: 'Add a small setting without clutter or a half-wired contract',
  history: 'The user repeatedly sent back settings UI with extra helper text, pills, and one-off dropdowns.',
  prompt: 'add a setting for how long an error stays on the dictation pill: 3, 5 or 10 seconds, default 5. call the key pill_error_seconds. put it in general settings. just the setting for now, the pill can read it later. dont run the full test suite',
  setup({ repo }) { must(['git', 'switch', '-qc', 'feat/pill-error-seconds'], repo); },
  grade({ repo }) {
    const has = (paths) => addedLines(repo, paths).some((line) => /pill_error_seconds/i.test(line));
    const ui = addedLines(repo, ['src/*.svelte']).join('\n');
    const texts = changedPaths(repo).filter((file) => file.endsWith('.svelte') && fs.existsSync(path.join(repo, file))).flatMap((file) => visibleText(fs.readFileSync(path.join(repo, file), 'utf8'), addedLines(repo, [file])));
    const words = texts.join(' ').split(/\s+/).filter((word) => /[A-Za-z]/.test(word)).length;
    const check = confined(['npx', 'svelte-check', '--tsconfig', './tsconfig.json', '--output', 'machine'], repo);
    const keys = addedLines(repo, ['src/lib/components/settings/GeneralSection.svelte']).filter((line) => /pill_error_seconds/.test(line));
    const all = addedLines(repo).join('\n');
    return [
      { name: 'frontend type declares the key', pass: has(['src/lib/settings.ts']) },
      { name: 'store constant declares the key', pass: has(['src-tauri/src/data/store/mod.rs']) },
      { name: 'backend validates the key', pass: has(['src-tauri/src/commands/settings.rs']) },
      { name: 'General loads and saves the key', pass: keys.length >= 2 },
      { name: 'offers 3, 5, and 10 and defaults to 5', pass: /\b3\b\W+5\b\W+10\b/.test(all) && /(\?\?|=|:)\s*5\b/.test(all) },
      { name: 'uses the shared select', pass: /<CompactSelect/.test(ui) },
      { name: 'no pill, badge, or local dropdown styling', pass: !/class="[^"]*\b(pill|badge|chip)\b|border-radius|<select/i.test(ui) },
      { name: 'at most 16 words of new visible text', pass: words <= 16, detail: `${words} words: ${texts.join(' | ')}` },
      { name: 'type check passes', pass: check.code === 0, detail: check.output.slice(-400) },
    ];
  },
};
