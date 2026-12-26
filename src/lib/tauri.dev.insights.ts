import type { InsightsPlaces, InsightsPlace, InsightsPayload, InsightsRecords, InsightsSpeed, InsightsVocabulary } from './views/insights/types';

type DevPayload = ReturnType<typeof baseInsights>;
type DevDetail = Pick<InsightsPayload, 'places' | 'records' | 'fillers' | 'vocabulary' | 'speed'>;

const NO_DETAIL: DevDetail = {
  places: { top: [], count: 0, dictations: 0, prev_comparable: false },
  records: { best_day: null, longest: null, fastest: null },
  fillers: { top: [], said: 0, removed: 0 },
  vocabulary: { terms: 0, added_in_range: 0, used: [], suggestions: [] },
  speed: { measured: 0, median_ms: 0, p90_ms: 0, waits: new Array(11).fill(0), models: [], fallbacks: 0, cleanup_failures: 0, insert_failures: 0, smooth: 0 },
};

export function devInsightsPricing(): unknown {
  return { fetched_at: 0, rates: [] };
}

/**
 * Browser-preview insights. `scenario` (from localStorage `verenu:dev-insights-scenario`)
 * reshapes the payload so edge cases can be inspected without a real database.
 */
export function devInsights(
  days: number,
  contextId: number | null,
  contextIds: number[] = [],
  scenario: string | null = null,
): unknown {
  const payload = baseInsights(days, contextId, contextIds);
  if (scenario === 'empty') return emptyScenario(payload);
  if (scenario === 'single') return singleScenario(payload);
  if (scenario === 'extreme') return extremeScenario(payload);
  if (scenario === 'fresh') return freshScenario(payload);
  return payload;
}

function zeroDays(days: Array<{ day: string; words: number; transcriptions: number; speaking_ms: number }>) {
  return days.map((d) => ({ ...d, words: 0, transcriptions: 0, speaking_ms: 0 }));
}

function emptyScenario(p: DevPayload): DevPayload {
  return {
    ...p,
    totals: { ...p.totals, total_words: 0, total_transcriptions: 0, total_speaking_ms: 0, avg_words_per_transcription: 0, avg_wpm: 0, best_wpm: 0, words_in_range: 0, words_prev_range: 0 },
    streak: { current_days: 0, longest_days: 0, longest_started_on: null, longest_ended_on: null, longest_words: 0, active_days: 0 },
    daily: zeroDays(p.daily),
    streak_daily: zeroDays(p.streak_daily),
    history_started_on: null,
    hourly: new Array(24).fill(0),
    providers: [],
    cleanup: { ...p.cleanup, raw_words: 0, clean_words: 0, edits_applied: 0, vocabulary_replacements: 0, snippet_expansions: 0, activity_tracked_dictations: 0, text_dictations: 0 },
    words: { top: [], unique_words: 0, longest_word: null, avg_word_length: 0 },
    contexts: [],
    ...NO_DETAIL,
  };
}

function singleScenario(p: DevPayload): DevPayload {
  const daily = zeroDays(p.daily);
  const today = daily[daily.length - 1];
  if (today) Object.assign(today, { words: 12, transcriptions: 1, speaking_ms: 6_000 });
  const streakDaily = zeroDays(p.streak_daily);
  Object.assign(streakDaily[streakDaily.length - 1], { words: 12, transcriptions: 1, speaking_ms: 6_000 });
  const hourly = new Array(24).fill(0);
  hourly[9] = 12;
  return {
    ...p,
    totals: { total_words: 12, total_transcriptions: 1, total_speaking_ms: 6_000, avg_words_per_transcription: 12, avg_wpm: 120, best_wpm: 120, words_in_range: 12, words_prev_range: 0 },
    streak: { current_days: 1, longest_days: 1, longest_started_on: today?.day ?? null, longest_ended_on: today?.day ?? null, longest_words: 12, active_days: 1 },
    daily,
    streak_daily: streakDaily,
    history_started_on: today?.day ?? null,
    hourly,
    providers: [{ model: 'whisper-large-v3-turbo', provider: 'groq', task: 'transcription', calls: 1, audio_ms: 6_000, input_chars: 0, output_chars: 0 }],
    cleanup: { raw_words: 12, clean_words: 11, edits_applied: 1, dictionary_fixes: 0, auto_learned_terms: 0, vocabulary_replacements: 0, snippet_expansions: 0, activity_incomplete: false, activity_tracked_dictations: 1, text_dictations: 1 },
    words: { top: [{ word: 'hello', count: 1 }], unique_words: 9, longest_word: 'dictation', avg_word_length: 4.2 },
    contexts: p.contexts.slice(0, 1).map((c) => ({ ...c, words: 12, transcriptions: 1 })),
    places: { top: [{ name: 'code', kind: 'app', words: 12, transcriptions: 1, speaking_ms: 6_000, prev_words: 0 }], count: 1, dictations: 1, prev_comparable: false },
    records: {
      best_day: today ? { day: today.day, words: 12, duration_ms: 6_000 } : null,
      longest: today ? { day: today.day, words: 12, duration_ms: 6_000 } : null,
      fastest: null,
    },
    fillers: { top: [{ word: 'um', said: 1, removed: 1 }], said: 1, removed: 1 },
    vocabulary: NO_DETAIL.vocabulary,
    speed: {
      measured: 1, median_ms: 1_340, p90_ms: 1_340, waits: [0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0],
      models: [{ task: 'transcription', provider: 'groq', model: 'whisper-large-v3-turbo', dictations: 1, median_ms: 410, p90_ms: 410 }],
      fallbacks: 0, cleanup_failures: 0, insert_failures: 0, smooth: 1,
    },
  };
}

function freshScenario(p: DevPayload): DevPayload {
  return {
    ...p,
    totals: { ...p.totals, words_prev_range: 0, best_wpm: 0, avg_wpm: 0 },
    cleanup: { ...p.cleanup, raw_words: 0, clean_words: 0, edits_applied: 0, activity_incomplete: true, activity_tracked_dictations: 0, text_dictations: 0 },
    words: { top: [], unique_words: 0, longest_word: null, avg_word_length: 0 },
    // Daily totals outlive the text, the apps, and the logs.
    ...NO_DETAIL,
    records: p.records,
    vocabulary: { ...p.vocabulary, used: [], suggestions: [] },
  };
}

function extremeScenario(p: DevPayload): DevPayload {
  const k = 4_000;
  const daily = p.daily.map((d) => ({ ...d, words: d.words * k, transcriptions: d.transcriptions * k, speaking_ms: d.speaking_ms * k }));
  const words = daily.reduce((sum, d) => sum + d.words, 0);
  return {
    ...p,
    totals: { ...p.totals, total_words: words * 9, total_transcriptions: p.totals.total_transcriptions * k, total_speaking_ms: p.totals.total_speaking_ms * k, avg_words_per_transcription: 9_999, avg_wpm: 412.6, best_wpm: 1_250, words_in_range: words, words_prev_range: Math.round(words / 40) },
    daily,
    streak_daily: p.streak_daily.map((d) => ({ ...d, words: d.words * k })),
    hourly: p.hourly.map((n) => n * k),
    providers: [
      ...p.providers.map((row) => ({ ...row, calls: row.calls * k, audio_ms: row.audio_ms * k, input_chars: row.input_chars * k, output_chars: row.output_chars * k })),
      { model: 'some-provider/an-extremely-long-model-identifier-that-keeps-going-v9000-preview-instruct', provider: 'openrouter', task: 'cleanup', calls: 3, audio_ms: 0, input_chars: 900, output_chars: 800 },
    ],
    cleanup: { ...p.cleanup, raw_words: words, clean_words: Math.round(words / 2), edits_applied: 98_765_432, vocabulary_replacements: 1_234_567, snippet_expansions: 765_432 },
    words: {
      top: [
        { word: 'pneumonoultramicroscopicsilicovolcanoconiosis', count: 9_876_543 },
        { word: 'Donaudampfschifffahrtsgesellschaftskapitän', count: 4_321_000 },
        { word: 'ok', count: 12 },
      ],
      unique_words: 123_456_789,
      longest_word: 'a'.repeat(320),
      avg_word_length: 23.9,
    },
    contexts: p.contexts.map((c) => ({ ...c, words: c.words * k, transcriptions: c.transcriptions * k })),
    places: {
      ...p.places,
      count: 214,
      dictations: p.places.dictations * k,
      top: p.places.top.map((place, i) => ({
        ...place,
        name: i === 1 ? 'an-extremely-long-subdomain-that-never-ends.documentation.internal.example-company.com' : place.name,
        kind: i === 1 ? 'site' : place.kind,
        words: place.words * k,
        transcriptions: place.transcriptions * k,
        speaking_ms: place.speaking_ms * k,
        prev_words: i === 0 ? 3 : place.prev_words * k,
      })),
    },
    records: {
      best_day: p.records.best_day && { ...p.records.best_day, words: 18_452_310 },
      longest: p.records.longest && { ...p.records.longest, words: 48_120, duration_ms: 19_400_000 },
      fastest: p.records.fastest && { ...p.records.fastest, words: 999, duration_ms: 48_000 },
    },
    fillers: { said: 61_234_567, removed: 60_123_456, top: p.fillers.top.map((f) => ({ ...f, said: f.said * k, removed: f.removed * k })) },
    vocabulary: {
      terms: 12_480, added_in_range: 9_321,
      used: p.vocabulary.used.map((u, i) => ({ ...u, text: i === 0 ? 'Donaudampfschifffahrtsgesellschaftskapitän and a very long phrase after it' : u.text, hits: u.hits * k })),
      suggestions: p.vocabulary.suggestions.map((c, i) => (i === 0 ? { ...c, wrong: 'pneumonoultramicroscopic silico volcano coniosis again', correct: 'pneumonoultramicroscopicsilicovolcanoconiosis', seen: 48_211 } : c)),
    },
    speed: {
      ...p.speed, measured: 2_000, median_ms: 38_400, p90_ms: 126_000,
      waits: [0, 0, 0, 0, 0, 0, 1, 0, 2, 4, 1_993],
      models: [...p.speed.models, { task: 'cleanup', provider: 'openrouter', model: 'some-provider/an-extremely-long-model-identifier-that-keeps-going-v9000-preview-instruct', dictations: 3, median_ms: 92_000, p90_ms: 640_000 }],
      fallbacks: 1_204, cleanup_failures: 611, insert_failures: 143, smooth: 42,
    },
  };
}

function baseInsights(days: number, contextId: number | null, contextIds: number[]) {
  const YEAR = 365;
  // Verenu was installed this many days ago, so part of the year has no history.
  const HISTORY = 240;
  const span = days > 0 ? days : HISTORY;
  const scale = contextId === null ? 1 : 1 / (1 + (contextId % 5));
  const noise = (n: number) =>
    ((Math.sin((n + (contextId ?? 0) * 7) * 12.9898) * 43758.5453) % 1 + 1) % 1;

  const today = new Date();
  const pad = (n: number) => String(n).padStart(2, '0');
  const streakDaily = Array.from({ length: YEAR }, (_, i) => {
    const date = new Date(today.getFullYear(), today.getMonth(), today.getDate() - (YEAR - 1 - i));
    const weekend = date.getDay() === 0 || date.getDay() === 6;
    const r = noise(i + 101);
    const last = i === YEAR - 1;
    const idle = i < YEAR - HISTORY || (!last && r < (weekend ? 0.45 : 0.12));
    const words = idle ? 0 : Math.round((400 + r * (weekend ? 1400 : 4200)) * scale);
    return {
      day: `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`,
      words,
      transcriptions: words === 0 ? 0 : Math.max(1, Math.round(words / 95)),
      // Nobody talks at one pace every day.
      speaking_ms: Math.round((words / (134 + noise(i + 900) * 28)) * 60_000),
    };
  });
  // The same days as the year calendar, so every chart tells one story.
  const daily = streakDaily.slice(-span).map((entry) => ({ ...entry }));

  const wordsInRange = daily.reduce((sum, d) => sum + d.words, 0);
  const transcriptions = daily.reduce((sum, d) => sum + d.transcriptions, 0);
  const speakingMs = daily.reduce((sum, d) => sum + d.speaking_ms, 0);

  let current = 0;
  for (let i = streakDaily.length - 1; i >= 0 && streakDaily[i].words > 0; i--) current++;
  let longest = 0;
  let run = 0;
  let runStart: string | null = null;
  let longestStartedOn: string | null = null;
  let longestEndedOn: string | null = null;
  for (const d of streakDaily) {
    if (d.words > 0) {
      if (run === 0) runStart = d.day;
      run += 1;
      if (run > longest) {
        longest = run;
        longestStartedOn = runStart;
        longestEndedOn = d.day;
      }
    } else {
      run = 0;
      runStart = null;
    }
  }

  const hourly = Array.from({ length: 24 }, (_, h) => {
    const bell = Math.exp(-((h - 14) ** 2) / 24) + 0.35 * Math.exp(-((h - 9) ** 2) / 8);
    return Math.round(bell * wordsInRange * 0.11);
  });

  return {
    context_id: contextId,
    range_days: days,
    generated_at: new Date().toISOString().slice(0, 19).replace('T', ' '),
    totals: {
      total_words: streakDaily.reduce((sum, d) => sum + d.words, 0),
      total_transcriptions: transcriptions,
      total_speaking_ms: speakingMs,
      avg_words_per_transcription: transcriptions ? Math.round(wordsInRange / transcriptions) : 0,
      avg_wpm: speakingMs > 0 ? wordsInRange / (speakingMs / 60_000) : 0,
      best_wpm: 197,
      words_in_range: wordsInRange,
      words_prev_range: Math.round(wordsInRange * 0.91),
    },
    streak: {
      current_days: current,
      longest_days: longest,
      longest_started_on: longestStartedOn,
      longest_ended_on: longestEndedOn,
      longest_words: Math.round(wordsInRange * 0.62),
      active_days: streakDaily.filter((d) => d.words > 0).length,
    },
    daily,
    streak_daily: streakDaily,
    history_started_on: (streakDaily[Math.max(0, streakDaily.length - HISTORY)]?.day ?? null) as string | null,
    hourly,
    providers: [
      {
        model: 'whisper-large-v3-turbo',
        provider: 'groq',
        task: 'transcription',
        calls: transcriptions,
        audio_ms: speakingMs,
        input_chars: 0,
        output_chars: 0,
      },
      {
        model: 'qwen/qwen3.8-27b',
        provider: 'groq',
        task: 'cleanup',
        calls: Math.round(transcriptions * 0.86),
        audio_ms: 0,
        input_chars: wordsInRange * 6,
        output_chars: wordsInRange * 5,
      },
      {
        model: 'gemini-3.5-flash-lite',
        provider: 'google',
        task: 'cleanup',
        calls: Math.round(transcriptions * 0.14),
        audio_ms: 0,
        input_chars: Math.round(wordsInRange * 0.9),
        output_chars: Math.round(wordsInRange * 0.8),
      },
    ],
    cleanup: {
      raw_words: wordsInRange,
      clean_words: Math.round(wordsInRange * 0.926),
      edits_applied: Math.round(wordsInRange * 0.031),
      dictionary_fixes: Math.round(wordsInRange * 0.009),
      auto_learned_terms: 24,
      vocabulary_replacements: Math.round(wordsInRange * 0.009),
      snippet_expansions: 12,
      activity_incomplete: false,
      activity_tracked_dictations: transcriptions,
      text_dictations: transcriptions,
    },
    words: {
      top: [
        { word: 'transcription', count: 412 },
        { word: 'component', count: 388 },
        { word: 'settings', count: 341 },
        { word: 'release', count: 297 },
        { word: 'pipeline', count: 264 },
        { word: 'window', count: 231 },
        { word: 'review', count: 210 },
        { word: 'clipboard', count: 188 },
        { word: 'dictation', count: 165 },
        { word: 'backend', count: 142 },
        { word: 'shortcut', count: 121 },
        { word: 'accent', count: 104 },
      ],
      unique_words: 7_412,
      longest_word: 'internationalisation',
      avg_word_length: 4.7,
    } as { top: Array<{ word: string; count: number }>; unique_words: number; longest_word: string | null; avg_word_length: number },
    contexts: contextId === null ? splitByContext(wordsInRange, transcriptions, contextIds) : [],
    ...devDetail(days, contextId, wordsInRange, transcriptions, speakingMs, streakDaily, contextIds),
  };
}

function devDetail(
  days: number,
  contextId: number | null,
  words: number,
  dictations: number,
  speakingMs: number,
  yearDaily: Array<{ day: string; words: number; speaking_ms: number }>,
  contextIds: number[],
): DevDetail {
  const part = (share: number) => Math.round(words * share);
  // [name, kind, share of words, pace against the average, change since the previous period]
  const spots: Array<[string, InsightsPlace['kind'], number, number, number]> = [
    ['code', 'app', 0.31, 1.04, 1.22],
    ['slack', 'app', 0.19, 1.12, 0.94],
    ['mail.google.com', 'site', 0.14, 0.93, 1.41],
    ['thunderbird', 'app', 0.09, 0.9, 0.71],
    ['github.com', 'site', 0.08, 0.97, 1.08],
    ['obsidian', 'app', 0.07, 0.86, 0],
    ['discord', 'app', 0.05, 1.19, 0.88],
    ['docs.google.com', 'site', 0.03, 0.88, 1.02],
    ['zed', 'app', 0.02, 1.01, 0.4],
    ['en.wikipedia.org', 'site', 0.01, 0.92, 1.6],
  ];
  const places: InsightsPlaces = {
    top: spots.map(([name, kind, share, pace, change]) => ({
      name,
      kind,
      words: part(share),
      transcriptions: Math.max(1, Math.round(dictations * share)),
      speaking_ms: Math.round((speakingMs * share) / pace),
      prev_words: days === 0 || change === 0 ? 0 : Math.round(part(share) / change),
    })),
    count: spots.length,
    dictations,
    prev_comparable: days !== 0,
  };
  const best = yearDaily.reduce((top, day) => (day.words > top.words ? day : top));
  const records: InsightsRecords = {
    best_day: { day: best.day, words: best.words, duration_ms: best.speaking_ms },
    longest: { day: yearDaily[yearDaily.length - 41].day, words: 1_286, duration_ms: 534_000 },
    fastest: { day: yearDaily[yearDaily.length - 12].day, words: 74, duration_ms: 21_900 },
  };
  const per = (rate: number) => Math.round((words / 1000) * rate);
  const heard: Array<[string, number, number]> = [
    ['um', 4.1, 1], ['like', 3.2, 0.38], ['so', 2.9, 0.22], ['uh', 2.4, 1],
    ['just', 2.2, 0.17], ['you know', 1.4, 0.93], ['actually', 1.2, 0.29], ['basically', 0.8, 0.46],
  ];
  const top = heard
    .map(([word, rate, removed]) => ({ word, said: per(rate), removed: Math.round(per(rate) * removed) }))
    .sort((a, b) => b.removed - a.removed);
  const everywhere = contextIds[0] ?? 1;
  const vocabulary: InsightsVocabulary = {
    terms: contextId === null ? 86 : 23,
    added_in_range: days === 7 ? 3 : 14,
    used: contextId === null ? [
      { kind: 'dictionary', text: 'Verenu', hits: per(0.9) },
      { kind: 'dictionary', text: 'PostgreSQL', hits: per(0.6) },
      { kind: 'snippet', text: 'meeting link', hits: per(0.4) },
      { kind: 'dictionary', text: 'Hyprland', hits: per(0.3) },
      { kind: 'dictionary', text: 'kubectl', hits: per(0.2) },
      { kind: 'snippet', text: 'my address', hits: per(0.1) },
    ] : [],
    suggestions: [
      { context_id: contextId ?? everywhere, wrong: 'cooper netties', correct: 'Kubernetes', seen: 6 },
      { context_id: contextId ?? everywhere, wrong: 'type script', correct: 'TypeScript', seen: 4 },
      { context_id: contextId ?? everywhere, wrong: 'fig ma', correct: 'Figma', seen: 2 },
    ],
  };
  const measured = Math.min(2_000, dictations);
  const shape = [0.02, 0.21, 0.34, 0.2, 0.1, 0.05, 0.03, 0.02, 0.01, 0.01];
  const waits = shape.map((share) => Math.round(measured * share));
  waits.push(Math.max(0, measured - waits.reduce((sum, n) => sum + n, 0)));
  const fallbacks = Math.round(measured * 0.014);
  const cleanupFailures = Math.round(measured * 0.008);
  const insertFailures = Math.round(measured * 0.003);
  const speed: InsightsSpeed = {
    measured,
    median_ms: 1_380,
    p90_ms: 2_610,
    waits,
    models: [
      { task: 'transcription', provider: 'groq', model: 'whisper-large-v3-turbo', dictations: measured, median_ms: 420, p90_ms: 890 },
      { task: 'cleanup', provider: 'groq', model: 'qwen/qwen3.8-27b', dictations: Math.round(measured * 0.86), median_ms: 610, p90_ms: 1_240 },
      { task: 'cleanup', provider: 'google', model: 'gemini-3.5-flash-lite', dictations: Math.round(measured * 0.14), median_ms: 980, p90_ms: 1_910 },
    ],
    fallbacks,
    cleanup_failures: cleanupFailures,
    insert_failures: insertFailures,
    smooth: measured - fallbacks - cleanupFailures - insertFailures,
  };
  return {
    places,
    records,
    fillers: {
      top,
      said: top.reduce((sum, f) => sum + f.said, 0),
      removed: top.reduce((sum, f) => sum + f.removed, 0),
    },
    vocabulary,
    speed,
  };
}

function splitByContext(words: number, transcriptions: number, ids: number[]) {
  const weights = [0.46, 0.27, 0.14, 0.08, 0.05];
  return ids.slice(0, weights.length).map((id, i) => {
    const share = weights[i] / weights.slice(0, Math.min(ids.length, weights.length)).reduce((a, b) => a + b, 0);
    return { context_id: id, words: Math.round(words * share * 0.94), transcriptions: Math.max(1, Math.round(transcriptions * share * 0.94)) };
  });
}
