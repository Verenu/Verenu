import { describe, expect, it } from 'vitest';
import { archiveSummary, diskSize, importMessage, type ArchiveStatus } from './dictationArchive';

const status = (values: Partial<ArchiveStatus>): ArchiveStatus => ({
  records: 0, imported: 0, recordings: 0, text_bytes: 0, audio_bytes: 0, oldest: null, last_error: null, ...values,
});

describe('dictation archive', () => {
  it('formats disk use without rounding up to 1000 of a unit', () => {
    expect(diskSize(999)).toBe('999 bytes');
    expect(diskSize(1500)).toBe('1.5 KB');
    expect(diskSize(999_900)).toBe('1.0 MB');
    expect(diskSize(231_000_000)).toBe('231 MB');
  });

  it('counts text and audio together and names what is present', () => {
    expect(archiveSummary(null)).toBe('Checking');
    expect(archiveSummary(status({}))).toBe('Nothing saved yet');
    expect(archiveSummary(status({ records: 1, text_bytes: 40_000 }))).toBe('1 dictation using 40 KB');
    expect(archiveSummary(status({ records: 1200, imported: 900, recordings: 10, text_bytes: 3_000_000, audio_bytes: 20_000_000 })))
      .toBe('1,200 dictations using 23 MB, 10 recordings (20 MB), 900 from history');
  });

  it('explains an import', () => {
    expect(importMessage({ imported: 0, already_archived: 0 })).toContain('no history');
    expect(importMessage({ imported: 0, already_archived: 4 })).toContain('already');
    expect(importMessage({ imported: 1, already_archived: 0 })).toContain('1 dictation from');
  });
});
