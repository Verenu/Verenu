// Loads benchmark cases: made-up ones from the repository, or your own from the
// dictation archive. The archive is only ever opened read-only.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';

export const SPLITS = ['dev', 'holdout'];

export function defaultArchive() {
  const base = process.platform === 'win32' ? process.env.APPDATA
    : process.platform === 'darwin' ? path.join(os.homedir(), 'Library', 'Application Support')
    : process.env.XDG_CONFIG_HOME || path.join(os.homedir(), '.config');
  return path.join(base, 'Verenu', 'dictation-archive', 'archive.db');
}

export function fixtureCases(file) {
  const parsed = JSON.parse(fs.readFileSync(file, 'utf8'));
  return parsed.cases.map((entry) => ({ profile: 'casual', intensity: 'light', instructions: '', evidence: '', alternate: null, ...entry }));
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
      const styles = record.settings?.style_prompt_instructions ?? {};
      cases.push({
        id: row.record_id,
        split: row.split,
        categories: JSON.parse(row.categories),
        spoken: inputs?.text ?? record.raw_transcript,
        alternate: inputs?.alternate ?? null,
        expected,
        profile,
        intensity,
        instructions: inputs?.instructions ?? '',
        evidence: inputs?.evidence ?? '',
        style: { cleanup: styles[intensity] || null, tone: styles[profile] || null },
        recorded_template: inputs?.custom_template ?? null,
        partial: !inputs,
      });
    }
    return { cases, skipped };
  } finally { db.close(); }
}

/** Refuses to write private results inside any Git checkout, where they could be committed. */
export function assertOutsideRepository(directory) {
  for (let current = path.resolve(directory); ; current = path.dirname(current)) {
    if (fs.existsSync(path.join(current, '.git'))) {
      throw new Error(`Results from your own dictations cannot be written inside the Git checkout ${current}`);
    }
    if (current === path.dirname(current)) return;
  }
}
