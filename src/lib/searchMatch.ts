export type MatchPart = { text: string; hit: boolean };

const whole = (text: string): MatchPart[] => (text ? [{ text, hit: false }] : []);

/** Every place the query appears, or, when it never appears as typed, every place one of its words does. */
export function splitText(text: string, query: string): MatchPart[] {
  const typed = query.trim();
  if (!typed) return whole(text);
  const escape = (value: string) => value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const split = (pattern: string) => text.split(new RegExp(`(${pattern})`, 'gi')).map((part, i) => ({ text: part, hit: i % 2 === 1 })).filter((part) => part.text);
  const phrase = split(typed.split(/\s+/).map(escape).join('\\s+'));
  if (phrase.some((part) => part.hit)) return phrase;
  const words = typed.split(/\s+/).filter((word) => word.length > 1);
  return words.length ? split(words.sort((a, b) => b.length - a.length).map(escape).join('|')) : whole(text);
}

/** The start of every word that begins with one of `starts`, longest first. */
export function splitWords(text: string, starts: readonly string[]): MatchPart[] {
  const parts: MatchPart[] = [];
  let rest = 0;
  for (const match of text.matchAll(/[\p{L}\p{N}]+/gu)) {
    const word = match[0].toLowerCase();
    const length = Math.max(0, ...starts.filter((start) => start && word.startsWith(start)).map((start) => start.length));
    if (!length) continue;
    if (match.index > rest) parts.push({ text: text.slice(rest, match.index), hit: false });
    parts.push({ text: match[0].slice(0, length), hit: true });
    rest = match.index + length;
  }
  if (rest < text.length) parts.push({ text: text.slice(rest), hit: false });
  return parts;
}
