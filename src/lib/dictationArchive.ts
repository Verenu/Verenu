export interface ArchiveStatus {
  records: number;
  imported: number;
  recordings: number;
  text_bytes: number;
  audio_bytes: number;
  oldest: string | null;
  last_error: string | null;
}

export interface ArchiveImport {
  imported: number;
  already_archived: number;
}

/** Decimal units, matching what file managers show for the exported folder. */
export function diskSize(bytes: number): string {
  if (bytes < 1000) return `${bytes} bytes`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let value = bytes;
  let unit = -1;
  // Moves up a unit when rounding would print 1000.
  do { value /= 1000; unit += 1; } while (value >= 999.5 && unit < units.length - 1);
  return `${value < 10 ? value.toFixed(1) : Math.round(value)} ${units[unit]}`;
}

const count = (value: number, noun: string) => `${value.toLocaleString('en-US')} ${noun}${value === 1 ? '' : 's'}`;

export function archiveSummary(status: ArchiveStatus | null): string {
  if (!status) return 'Checking';
  if (status.records === 0) return 'Nothing saved yet';
  const parts = [`${count(status.records, 'dictation')} using ${diskSize(status.text_bytes + status.audio_bytes)}`];
  if (status.recordings > 0) parts.push(`${count(status.recordings, 'recording')} (${diskSize(status.audio_bytes)})`);
  if (status.imported > 0) parts.push(`${status.imported.toLocaleString('en-US')} from history`);
  return parts.join(', ');
}

export function importMessage(result: ArchiveImport): string {
  if (result.imported === 0) {
    return result.already_archived === 0 ? 'There is no history to import.' : 'Your history is already in the archive.';
  }
  return `Imported ${count(result.imported, 'dictation')} from history. Details that history does not keep, such as the prompt, are marked as missing.`;
}
