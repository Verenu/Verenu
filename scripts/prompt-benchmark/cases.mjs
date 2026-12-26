// Loads benchmark cases: made-up ones from the repository, or your own from the
// dictation archive. The archive is only ever opened read-only.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';

export const SPLITS = ['dev', 'holdout'];

const normal = (text) => text.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean).join(' ');

/** Preferred spellings from the vocabulary evidence, which the prompt asks the model to use. */
const vocabulary = (evidence) => [...evidence.matchAll(/preferred: "([^"\n]+)"/g)].map((match) => match[1]);

/** The version of the cleanup prompt built into this checkout. */
export function checkoutPromptVersion(root) {
  const source = fs.readFileSync(path.join(root, 'src-tauri', 'src', 'pipeline', 'stages_cleanup.rs'), 'utf8');
  const version = /CLEANUP_PROMPT_VERSION: &str = "([^"]+)"/.exec(source)?.[1];
  if (!version) throw new Error('The cleanup prompt version could not be read from this checkout');
  return version;
}

/** Whether the prompt a dictation really used can be rebuilt here. */
export const canReplayRecorded = (entry, version) => !entry.partial && (Boolean(entry.recorded_template) || entry.recorded_prompt_version === version);

export function defaultArchive() {
  const base = process.platform === 'win32' ? process.env.APPDATA
    : process.platform === 'darwin' ? path.join(os.homedir(), 'Library', 'Application Support')
    : process.env.XDG_CONFIG_HOME || path.join(os.homedir(), '.config');
  return path.join(base, 'Verenu', 'dictation-archive', 'archive.db');
}

export function fixtureCases(file) {
  const parsed = JSON.parse(fs.readFileSync(file, 'utf8'));
  return parsed.cases.map((entry) => ({ profile: 'casual', intensity: 'light', instructions: '', evidence: '', alternate: null, ...entry, terms: [...(entry.terms ?? []), ...vocabulary(entry.evidence ?? '')] }));
}

/** Labelled archive records. A record that cannot be replayed is returned in `skipped` with the reason. */
export function archiveCases(file) {
  if (!fs.existsSync(file)) throw new Error(`There is no dictation archive at ${file}`);
  const db = new DatabaseSync(file, { readOnly: true });
  try {
    if (!db.prepare("SELECT 1 FROM sqlite_master WHERE name='labels'").get()) return { cases: [], skipped: [] };
    const rows = db.prepare('SELECT l.*, r.payload FROM labels l JOIN records r ON r.id = l.record_id ORDER BY r.created_at, r.id').all();
    const cases = [];
    const skipped = [];
    for (const row of rows) {
      const record = JSON.parse(row.payload);
      const inputs = record.prompt_inputs;
      const profile = row.profile ?? inputs?.profile;
      const intensity = row.intensity ?? inputs?.intensity;
      const expected = row.verdict === 'good' ? record.output : row.expected;
      const reason = !expected?.trim() ? 'no expected text'
        : !profile || !intensity ? 'history did not record the tone or cleanup level'
        : !['light', 'medium', 'high'].includes(intensity) ? 'its cleanup level does not use a model' : null;
      if (reason) { skipped.push({ id: row.record_id, reason }); continue; }
      // Vocabulary, snippets and other app steps run after the model. When the user approved
      // the result, the reply it was made from is just as right as the result.
      const reply = record.cleanup_result === 'completed' ? record.cleanup_calls?.findLast((call) => call.output && !call.error)?.output : null;
      const styles = record.settings?.style_prompt_instructions ?? {};
      cases.push({
        id: row.record_id,
        split: row.split,
        categories: JSON.parse(row.categories),
        spoken: inputs?.text ?? record.raw_transcript,
        alternate: inputs?.alternate ?? null,
        expected,
        accepted: row.verdict === 'good' && reply ? [reply] : [],
        terms: vocabulary(inputs?.evidence ?? ''),
        profile,
        intensity,
        instructions: inputs?.instructions ?? '',
        evidence: inputs?.evidence ?? '',
        style: { cleanup: styles[intensity] || null, tone: styles[profile] || null },
        recorded_template: inputs?.custom_template ?? null,
        recorded_prompt_version: record.settings?.prompt_version ?? null,
        partial: !inputs,
      });
    }
    // The split follows the raw transcript, but a second speech model's text is sent too.
    const inputsOf = (entry) => [entry.spoken, entry.alternate ?? ''].map(normal).filter(Boolean);
    const heldBack = new Set(cases.filter((entry) => entry.split === 'holdout').flatMap(inputsOf));
    const usable = cases.filter((entry) => {
      const overlaps = entry.split === 'dev' && inputsOf(entry).some((text) => heldBack.has(text));
      if (overlaps) skipped.push({ id: entry.id, reason: 'it has the same words as a held-back case' });
      return !overlaps;
    });
    return { cases: usable, skipped };
  } finally { db.close(); }
}

/** Refuses to write private results inside any Git checkout, where they could be committed. */
export function assertOutsideRepository(directory) {
  let existing = path.resolve(directory);
  while (!fs.existsSync(existing)) existing = path.dirname(existing);
  // The real path, so a link into a checkout is noticed.
  for (let current = fs.realpathSync(existing); ; current = path.dirname(current)) {
    if (fs.existsSync(path.join(current, '.git'))) {
      throw new Error(`Results from your own dictations cannot be written inside the Git checkout ${current}`);
    }
    if (current === path.dirname(current)) return;
  }
}
