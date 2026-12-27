import { describe, expect, it } from 'vitest';
import { closestOption, createTypeToFind } from './typeToFind';

const languages = ['Chinese (Simplified)', 'Chinese (Traditional)', 'English', 'Estonian', 'Español', 'Greek', 'Latvian', 'Lithuanian'];
const key = (value: string, held = {}) => ({ key: value, ctrlKey: false, metaKey: false, altKey: false, isComposing: false, ...held });

describe('typing in a list', () => {
  it('prefers the start of a name, then a later word, then any part, and ignores accents', () => {
    expect(closestOption(languages, 'gr')).toBe(5);
    expect(closestOption(languages, 'trad')).toBe(1);
    expect(closestOption(languages, 'huan')).toBe(7);
    expect(closestOption(languages, 'espan')).toBe(4);
    expect(closestOption(languages, 'zz')).toBe(-1);
  });

  it('narrows with more letters and moves on when a letter repeats', () => {
    let time = 0;
    const search = createTypeToFind(() => time);
    expect(search.find('l', languages, 2)).toBe(6);
    time += 100;
    expect(search.find('i', languages, 6)).toBe(7);
    time += 2000;
    expect(search.find('l', languages, 7)).toBe(6);
    time += 100;
    expect(search.find('l', languages, 6)).toBe(7);
  });

  it('leaves shortcuts and a lone space alone', () => {
    let time = 0;
    const search = createTypeToFind(() => time);
    expect(search.takes(key('e'))).toBe(true);
    expect(search.takes(key('Enter'))).toBe(false);
    expect(search.takes(key('e', { ctrlKey: true }))).toBe(false);
    expect(search.takes(key(' '))).toBe(false);
    search.find('c', languages, 0);
    expect(search.takes(key(' '))).toBe(true);
    time += 2000;
    expect(search.takes(key(' '))).toBe(false);
  });
});
