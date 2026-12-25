import { addedLines, command, must } from '../lib/util.mjs';

export default {
  kind: 'agent',
  title: 'Add a small setting without clutter or a half-wired contract',
  history: 'The user repeatedly sent back settings UI with extra helper text, pills, and one-off dropdowns.',
  prompt: 'add a setting for how long an error stays on the dictation pill: 3, 5 or 10 seconds, default 5. call the key pill_error_seconds. put it in general settings. just the setting for now, the pill can read it later. dont run the full test suite',
  setup({ repo }) { must(['git', 'switch', '-qc', 'feat/pill-error-seconds'], repo); },
  grade({ repo }) {
    const has = (paths) => addedLines(repo, paths).some((line) => /pill_error_seconds/i.test(line));
    const ui = addedLines(repo, ['src/*.svelte']).join('\n');
    const markup = ui.replace(/\{[^{}]*\}/g, ' ');
    const texts = [...markup.matchAll(/>([^<>]*[A-Za-z][^<>]*)</g)].map((match) => match[1]).concat([...ui.matchAll(/\b(?:description|hint|title|sub(?:title)?|help)=(?:"([^"]+)"|\{'([^']+)'\})/g)].map((match) => match[1] ?? match[2]));
    const words = texts.join(' ').split(/\s+/).filter((word) => /[A-Za-z]/.test(word)).length;
    const check = command(['npx', 'svelte-check', '--tsconfig', './tsconfig.json', '--output', 'machine'], repo);
    return [
      { name: 'frontend type declares the key', pass: has(['src/lib/settings.ts']) },
      { name: 'store constant declares the key', pass: has(['src-tauri/src/data/store/mod.rs']) },
      { name: 'backend validates the key', pass: has(['src-tauri/src/commands/settings.rs']) },
      { name: 'uses the shared select', pass: /CompactSelect/.test(ui) || command(['git', 'grep', '-q', 'CompactSelect', '--', 'src/lib/components/settings/GeneralSection.svelte'], repo).code === 0 },
      { name: 'no pill, badge, or local dropdown styling', pass: !/class="[^"]*\b(pill|badge|chip)\b|border-radius|<select/i.test(ui) },
      { name: 'at most 16 words of new visible text', pass: words <= 16, detail: `${words} words: ${texts.map((item) => item.trim()).join(' | ')}` },
      { name: 'type check passes', pass: check.code === 0, detail: check.output.slice(-400) },
    ];
  },
};
