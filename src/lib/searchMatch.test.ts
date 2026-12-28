import { describe, expect, it } from 'vitest';
import { splitText, splitWords } from './searchMatch';

const hits = (parts: { text: string; hit: boolean }[]) => parts.filter((part) => part.hit).map((part) => part.text);
const joined = (parts: { text: string; hit: boolean }[]) => parts.map((part) => part.text).join('');

describe('marking what a search found', () => {
  it('marks the phrase as typed, in any case', () => {
    const text = 'The Design review moved. Another design  review is on Friday.';
    expect(hits(splitText(text, ' design review '))).toEqual(['Design review', 'design  review']);
    expect(joined(splitText(text, 'design review'))).toBe(text);
  });

  it('falls back to the words when the phrase never appears', () => {
    expect(hits(splitText('Review the new design', 'design review'))).toEqual(['Review', 'design']);
    expect(hits(splitText('Nothing here', 'zebra'))).toEqual([]);
  });

  it('reads symbols as text and leaves an empty query alone', () => {
    expect(hits(splitText('Costs $5 (about)', '$5 (a'))).toEqual(['$5 (a']);
    expect(splitText('Anything', '  ')).toEqual([{ text: 'Anything', hit: false }]);
    expect(splitText('', 'x')).toEqual([]);
  });

  it('marks only the start of a word in a setting name', () => {
    const parts = splitWords('Mute other audio, muted again', ['mut', 'mute', 'gain']);
    expect(hits(parts)).toEqual(['Mute', 'mute']);
    expect(joined(parts)).toBe('Mute other audio, muted again');
  });
});
