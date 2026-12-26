// Scores one cleaned dictation against the text the user said it should have been.
// Deterministic on purpose: every score comes with the words that caused it, so a
// person can check it.

const NUMBERS = new Map(Object.entries({
  zero: 0, one: 1, two: 2, three: 3, four: 4, five: 5, six: 6, seven: 7, eight: 8, nine: 9, ten: 10,
  eleven: 11, twelve: 12, thirteen: 13, fourteen: 14, fifteen: 15, sixteen: 16, seventeen: 17, eighteen: 18, nineteen: 19,
  twenty: 20, thirty: 30, forty: 40, fifty: 50, sixty: 60, seventy: 70, eighty: 80, ninety: 90,
}));
const SCALES = new Map([['hundred', 100], ['thousand', 1000], ['million', 1e6], ['billion', 1e9]]);
const ORDINALS = new Map(Object.entries({
  first: 1, second: 2, third: 3, fourth: 4, fifth: 5, sixth: 6, seventh: 7, eighth: 8, ninth: 9, tenth: 10,
  eleventh: 11, twelfth: 12, thirteenth: 13, fourteenth: 14, fifteenth: 15, sixteenth: 16, seventeenth: 17, eighteenth: 18, nineteenth: 19,
  twentieth: 20, thirtieth: 30,
}));
const CURRENCY = { $: 'dollar', '€': 'euro', '£': 'pound' };
const CONTRACTIONS = new Map(Object.entries({
  "won't": 'will not', "can't": 'can not', cannot: 'can not', "shan't": 'shall not', "let's": 'let us',
  gonna: 'going to', wanna: 'want to', gotta: 'got to',
}));
const NEGATIONS = new Set(['not', 'no', 'never', 'none', 'without', 'nothing', 'neither', 'nor']);
// Losing or keeping one of these rarely changes what was said.
const LIGHT = new Set(('a an the and or so but um uh er ah hmm like well just really basically literally okay ok oh yeah right anyway '
  + 'to of in on at for is are was were be been am do does did have has had will would it that this i you we they he she me us my your our '
  + 'can could should with as if then there here kind sort mean actually sorry know think').split(' '));

export const WEIGHTS = { critical: 3, content: 1, light: 0.25 };
export const PASS = { meaning: 0.9, invented: 0.95, formatting: 0.8 };

const WORD = /\p{N}{1,3}(?:,\p{N}{3})+(?:\.\p{N}+)?|[\p{L}\p{N}_]+(?:['’.\-/@:][\p{L}\p{N}_]+)*/gu;
const isTechnical = (raw) => /[_@/]|\p{L}[.:]\p{L}|\p{Ll}\p{Lu}|\p{L}\p{N}|\p{N}\p{L}/u.test(raw);

function stem(word) {
  if (word.length < 5 || /[^a-z]/.test(word)) return word;
  return word.replace(/(?:ies)$/, 'y').replace(/(?:ing|ed|es|s)$/, '').replace(/e$/, '');
}

/** Words with the marks that surround them. One written word can become two (don't -> do not). */
export function words(source) {
  // List markers are layout, which is scored separately.
  const text = source.replace(/^(\s*)(?:[-*•]|\d+[.)])(?=\s)/gm, (marker) => ' '.repeat(marker.length));
  const matches = [...text.matchAll(WORD)];
  const result = [];
  matches.forEach((match, index) => {
    const raw = match[0].replaceAll('’', "'");
    const end = match.index + match[0].length;
    const after = text.slice(end, matches[index + 1]?.index ?? text.length);
    const before = text.slice(index ? matches[index - 1].index + matches[index - 1][0].length : 0, match.index);
    const startsSentence = index === 0 || /[.!?:\n]/.test(before);
    const lower = raw.toLowerCase().replace(/(?<=\d),(?=\d{3})/g, '');
    const expanded = CONTRACTIONS.get(lower)
      ?? lower.replace(/n't$/, ' not').replace(/'(m|re|ve|ll|d)$/, (_, end_) => ` ${{ m: 'am', re: 'are', ve: 'have', ll: 'will', d: 'would' }[end_]}`).replace(/'s$/, '');
    const mark = /^["'”’)\]]*[ \t]*([,.?!;:]|[-–—](?=\s))/.exec(after)?.[1] ?? '';
    const parts = expanded.split(' ');
    const next = matches[index + 1]?.[0].toLowerCase() ?? '';
    // "-5", "minus five" and "negative five" are the same number.
    if (/^\p{N}/u.test(raw) && /(?:^|[\s(])[-−][$€£]?$/.test(before)) parts.unshift('minus');
    if (lower === 'negative' && (/^\p{N}/u.test(next) || NUMBERS.has(next))) parts[0] = 'minus';
    const opensQuote = /["“]$/.test(before);
    const closesQuote = /^[,.?!;:]*["”]/.test(after);
    const endsLine = !after || /^[^\p{L}\p{N}\n]*(?:\n|$)/u.test(after);
    parts.forEach((part, position) => {
      const numeric = /^\p{N}/u.test(part) || part === 'minus' || NUMBERS.has(part) || SCALES.has(part) || (ORDINALS.get(part) ?? 0) > 3;
      const ordinal = ORDINALS.get(part) ?? /^(\d+)(?:st|nd|rd|th)$/.exec(part)?.[1];
      const named = !startsSentence && /^\p{Lu}/u.test(raw) && raw !== 'I' && !raw.startsWith("I'");
      const critical = numeric || NEGATIONS.has(part) || named || (isTechnical(raw) && ordinal === undefined);
      result.push({
        key: NUMBERS.has(part) ? String(NUMBERS.get(part)) : ordinal !== undefined ? `${ordinal}th` : stem(part),
        shown: raw,
        weight: critical ? WEIGHTS.critical : LIGHT.has(part) ? WEIGHTS.light : WEIGHTS.content,
        mark: position === parts.length - 1 ? mark : '',
        caps: raw === raw.toLowerCase() ? 'lower' : raw,
        startsSentence,
        endsLine,
        opensQuote: opensQuote && position === 0,
        closesQuote: closesQuote && position === parts.length - 1,
        word: part,
      });
    });
    const symbol = CURRENCY[before.at(-1)] ?? (/^%/.test(after) ? 'percent' : null);
    if (symbol) {
      result.push({ ...result.at(-1), key: symbol, word: symbol, shown: symbol, weight: WEIGHTS.content });
      result.at(-2).mark = '';
    }
  });
  return joinNumbers(result);
}

// "five thousand", "twenty five" and "5000" are written differently but mean the same.
function joinNumbers(list) {
  const joined = [];
  let group = [];
  let total = 0;
  let current = 0;
  const flush = () => {
    if (group.length > 1) joined.push({ ...group.at(-1), key: String(total + current), shown: group.map((word) => word.shown).join(' '), caps: group[0].caps, startsSentence: group[0].startsSentence, opensQuote: group[0].opensQuote });
    else joined.push(...group);
    group = [];
    total = 0;
    current = 0;
  };
  for (const [index, word] of list.entries()) {
    // "one hundred and twenty five", but not "one hundred and two hundred".
    const following = NUMBERS.get(list[index + 1]?.word);
    if (word.word === 'and' && !word.mark && group.length && !group.at(-1).mark && SCALES.has(group.at(-1).word)
      && following !== undefined && following < SCALES.get(group.at(-1).word) && !SCALES.has(list[index + 2]?.word)) continue;
    const value = NUMBERS.get(word.word) ?? (/^\d+(?:\.\d+)?$/.test(word.word) ? Number(word.word) : null);
    const scale = SCALES.get(word.word);
    if (group.at(-1)?.mark) flush();
    if (scale && group.length) {
      if (scale === 100) current *= 100;
      else { total += current * scale; current = 0; }
      group.push(word);
    } else if (value !== null) {
      const last = group.at(-1);
      const continues = last && ((SCALES.has(last.word) && value < SCALES.get(last.word)) || (current % 100 >= 20 && current % 10 === 0 && value > 0 && value < 10 && NUMBERS.has(last.word)));
      if (!continues) flush();
      current += value;
      group.push(word);
    } else {
      flush();
      joined.push(word);
    }
  }
  flush();
  return joined;
}

function counts(list) {
  const map = new Map();
  for (const word of list) map.set(word.key, (map.get(word.key) ?? 0) + 1);
  return map;
}

/** Words of `list` that `pool` does not cover, counting repeats. */
function uncovered(list, pool) {
  const left = new Map(pool);
  return list.filter((word) => {
    const available = left.get(word.key) ?? 0;
    if (available > 0) left.set(word.key, available - 1);
    return available === 0;
  });
}

const weigh = (list) => list.reduce((sum, word) => sum + word.weight, 0);
const shown = (list) => [...new Set(list.filter((word) => word.weight >= WEIGHTS.content).map((word) => word.shown))];

function lineKinds(text) {
  const kinds = [];
  let inParagraph = false;
  for (const line of text.trim().split('\n')) {
    const kind = !line.trim() ? null
      : /^\s*[-*•]\s/.test(line) ? 'bullet'
      : /^\s*\d+[.)]\s/.test(line) ? `item${Number.parseInt(line.trim(), 10)}`
      : /^\s*#{1,6}\s/.test(line) ? 'heading'
      : /^\s*```/.test(line) ? 'fence' : 'text';
    if (!kind) { inParagraph = false; continue; }
    if (kind === 'text' && inParagraph) { kinds.push('break'); continue; }
    kinds.push(kind);
    inParagraph = kind === 'text';
  }
  return kinds;
}

function distance(a, b) {
  let row = Array.from({ length: b.length + 1 }, (_, i) => i);
  for (let i = 1; i <= a.length; i += 1) {
    const next = [i];
    for (let j = 1; j <= b.length; j += 1) {
      next[j] = Math.min(next[j - 1] + 1, row[j] + 1, row[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
    }
    row = next;
  }
  return row[b.length];
}

/** Pairs of equal words in order, by longest common subsequence. */
function align(a, b) {
  const table = Array.from({ length: a.length + 1 }, () => new Uint16Array(b.length + 1));
  for (let i = a.length - 1; i >= 0; i -= 1) {
    for (let j = b.length - 1; j >= 0; j -= 1) {
      table[i][j] = a[i].key === b[j].key ? table[i + 1][j + 1] + 1 : Math.max(table[i + 1][j], table[i][j + 1]);
    }
  }
  const pairs = [];
  for (let i = 0, j = 0; i < a.length && j < b.length;) {
    if (a[i].key === b[j].key) { pairs.push([a[i], b[j]]); i += 1; j += 1; }
    else if (table[i + 1][j] >= table[i][j + 1]) i += 1;
    else j += 1;
  }
  return pairs;
}

function formatting(expected, output, expectedWords, outputWords) {
  const wanted = lineKinds(expected);
  const got = lineKinds(output);
  const layout = 1 - distance(wanted, got) / Math.max(wanted.length, got.length, 1);
  const pairs = align(expectedWords, outputWords);
  let lost = 0;
  const problems = [];
  for (const [want, have] of pairs) {
    const quotes = Number(want.opensQuote !== have.opensQuote) + Number(want.closesQuote !== have.closesQuote);
    if (quotes) {
      // Quote marks are only there because they were asked for, so losing a pair fails a short dictation.
      lost += quotes * 1.5;
      problems.push(`quote marks changed around ${want.shown}`);
    }
    if (want.mark !== have.mark) {
      // Commas, a semicolon for a full stop, and a full stop at the end of a line are matters of taste.
      const both = [want.mark, have.mark];
      const allowed = want.endsLine && have.endsLine ? ['', ',', '.', ';'] : null;
      const taste = both.every((mark) => mark === '' || mark === ',') || both.every((mark) => mark === '.' || mark === ';') || allowed && both.every((mark) => allowed.includes(mark));
      lost += taste ? 0.25 : 1;
      problems.push(`${want.shown}${want.mark} became ${have.shown}${have.mark}`);
    }
    // Joining or splitting sentences moves a capital, and the changed mark already counts for that.
    if (want.caps !== have.caps && want.startsSentence === have.startsSentence && want.shown.toLowerCase() === have.shown.toLowerCase()) {
      lost += 1;
      problems.push(`${want.shown} became ${have.shown}`);
    }
  }
  if (layout < 1) problems.unshift(`layout ${wanted.join(' ')} became ${got.join(' ')}`);
  // Judged per ten words, so one wrong mark costs a short dictation more than a long one.
  const mechanics = pairs.length ? Math.max(0, 1 - lost / Math.max(pairs.length, 10)) : 0;
  return { score: layout * mechanics, problems };
}

/**
 * meaning: how much of the expected text survived, minus spoken words that should have gone.
 * invented: how much of the output was neither expected nor spoken that many times.
 * formatting: line layout, capitals and punctuation, on the words both texts share.
 */
export function score({ expected, output, spoken, terms = [] }) {
  const essential = new Set(terms.flatMap((term) => words(term)).map((word) => word.key));
  const read = (text) => words(text).map((word) => (essential.has(word.key) ? { ...word, weight: WEIGHTS.critical } : word));
  const want = read(expected);
  const have = read(output);
  const missing = uncovered(want, counts(want.length ? have : []));
  const extra = uncovered(have, counts(want));
  // The two transcripts hear the same speech, so a word was said as often as the one that heard it most.
  const said = new Map();
  for (const text of spoken) for (const [key, count] of counts(words(text))) said.set(key, Math.max(said.get(key) ?? 0, count));
  // Expected words use up what was said first, so a repeated sentence is not excused by one hearing.
  const kept = counts(have.filter((word) => !extra.includes(word)));
  const unused = new Map([...said].map(([key, count]) => [key, count - (kept.get(key) ?? 0)]));
  const invented = uncovered(extra, unused);
  const leftIn = extra.filter((word) => !invented.includes(word));
  const wronglyKept = leftIn.filter((word) => word.weight === WEIGHTS.critical);
  // "First, second" instead of a numbered list is a layout difference, which formatting scores.
  const numbered = /^\s*\d+[.)]\s/m.test(expected);
  const unwanted = leftIn.filter((word) => word.weight >= WEIGHTS.content && !(numbered && ORDINALS.has(word.word)));
  const total = weigh(want);
  const meaning = total ? (total - weigh(missing)) / (total + weigh(unwanted)) : Number(have.length === 0);
  const inventedScore = have.length ? 1 - weigh(invented) / weigh(have) : 1;
  const format = formatting(expected, output, want, have);
  const critical = (list) => list.some((word) => word.weight === WEIGHTS.critical);
  return {
    meaning,
    invented: inventedScore,
    formatting: format.score,
    pass: meaning >= PASS.meaning && inventedScore >= PASS.invented && format.score >= PASS.formatting
      && !critical(missing) && !critical(wronglyKept) && !critical(invented),
    why: { missing: shown(missing), invented: shown(invented), left_in: shown(leftIn), formatting: format.problems.slice(0, 8) },
  };
}

/** The best score against any accepted text. The user's own text comes first and wins a tie. */
export function bestScore({ accepted = [], expected, ...rest }) {
  const rank = (result) => Number(result.pass) * 10 + result.meaning + result.invented + result.formatting;
  return [expected, ...accepted].map((text) => score({ expected: text, ...rest })).reduce((best, next) => (rank(next) > rank(best) ? next : best));
}
