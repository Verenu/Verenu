export type InsightsRange = 7 | 30 | 90 | 0;

export interface InsightsTotals {
  total_words: number;
  total_transcriptions: number;
  total_speaking_ms: number;
  avg_words_per_transcription: number;
  avg_wpm: number;
  best_wpm: number;
  words_in_range: number;
  words_prev_range: number;
}

export interface InsightsStreak {
  current_days: number;
  longest_days: number;
  longest_started_on: string | null;
  longest_ended_on: string | null;
  longest_words: number;
  active_days: number;
}

export interface InsightsDay {
  day: string;
  words: number;
  transcriptions: number;
  speaking_ms: number;
}

export interface InsightsProviderUsage {
  model: string;
  provider: 'groq' | 'openai' | 'google' | 'assemblyai' | 'openrouter' | 'xai' | 'local' | 'apple-intelligence';
  task: 'transcription' | 'cleanup';
  calls: number;
  audio_ms: number;
  input_chars: number;
  output_chars: number;
}

export interface InsightsCleanup {
  raw_words: number;
  clean_words: number;
  edits_applied: number;
  dictionary_fixes: number;
  auto_learned_terms: number;
  vocabulary_replacements: number;
  snippet_expansions: number;
  activity_incomplete: boolean;
  activity_tracked_dictations: number;
  /** Dictations in range whose text is still saved; absent from older backends. */
  text_dictations?: number;
}

export interface InsightsWords {
  top: Array<{ word: string; count: number }>;
  unique_words: number;
  longest_word: string | null;
  avg_word_length: number;
}

export interface InsightsContextUsage {
  context_id: number;
  words: number;
  transcriptions: number;
}

export interface InsightsPlace {
  /** Process name for an app, domain for a site. */
  name: string;
  kind: 'app' | 'site';
  words: number;
  transcriptions: number;
  speaking_ms: number;
  prev_words: number;
}

export interface InsightsPlaces {
  top: InsightsPlace[];
  /** Every app and site in range, including those past the end of `top`. */
  count: number;
  /** Saved dictations these figures cover. Deleted history leaves no app or site behind. */
  dictations: number;
  /** Saved dictations where Verenu could not tell the app or site. */
  unknown: number;
  /** Whether the previous period is still fully saved, so `prev_words` is a fair comparison. */
  prev_comparable: boolean;
}

export interface InsightsRecord {
  day: string;
  words: number;
  duration_ms: number;
}

/** All-time bests. They do not follow the selected range. */
export interface InsightsRecords {
  best_day: InsightsRecord | null;
  longest: InsightsRecord | null;
  fastest: InsightsRecord | null;
}

export interface InsightsFillers {
  top: Array<{ word: string; said: number; removed: number }>;
  said: number;
  removed: number;
}

export interface InsightsCorrection {
  context_id: number;
  wrong: string;
  correct: string;
  seen: number;
}

export interface InsightsVocabulary {
  terms: number;
  added_in_range: number;
  /** Empty when scoped to one context: the usage ledger does not record contexts. */
  used: Array<{ kind: 'dictionary' | 'snippet'; text: string; hits: number }>;
  suggestions: InsightsCorrection[];
}

export interface InsightsModelSpeed {
  task: string;
  provider: string;
  model: string;
  dictations: number;
  median_ms: number;
  p90_ms: number;
}

/** Waits run from letting go of the shortcut to the text being inserted. */
export interface InsightsSpeed {
  measured: number;
  median_ms: number;
  p90_ms: number;
  /** Dictations per half second of waiting. The last bucket holds everything slower. */
  waits: number[];
  models: InsightsModelSpeed[];
  fallbacks: number;
  cleanup_failures: number;
  insert_failures: number;
  smooth: number;
}

export interface InsightsPayload {
  context_id: number | null;
  range_days: number;
  generated_at: string;
  totals: InsightsTotals;
  streak: InsightsStreak;
  daily: InsightsDay[];
  streak_daily: InsightsDay[];
  history_started_on: string | null;
  hourly: number[];
  providers: InsightsProviderUsage[];
  cleanup: InsightsCleanup;
  words: InsightsWords;
  /** Per-context words in range. Empty when scoped to one context; absent from older backends. */
  contexts?: InsightsContextUsage[];
  places: InsightsPlaces;
  records: InsightsRecords;
  fillers: InsightsFillers;
  vocabulary: InsightsVocabulary;
  speed: InsightsSpeed;
}

export const EMPTY_INSIGHTS: InsightsPayload = {
  context_id: null,
  range_days: 30,
  generated_at: '',
  totals: {
    total_words: 0,
    total_transcriptions: 0,
    total_speaking_ms: 0,
    avg_words_per_transcription: 0,
    avg_wpm: 0,
    best_wpm: 0,
    words_in_range: 0,
    words_prev_range: 0,
  },
  streak: {
    current_days: 0,
    longest_days: 0,
    longest_started_on: null,
    longest_ended_on: null,
    longest_words: 0,
    active_days: 0,
  },
  daily: [],
  streak_daily: [],
  history_started_on: null,
  hourly: new Array(24).fill(0),
  providers: [],
  cleanup: {
    raw_words: 0,
    clean_words: 0,
    edits_applied: 0,
    dictionary_fixes: 0,
    auto_learned_terms: 0,
    vocabulary_replacements: 0,
    snippet_expansions: 0,
    activity_incomplete: false,
    activity_tracked_dictations: 0,
  },
  words: { top: [], unique_words: 0, longest_word: null, avg_word_length: 0 },
  contexts: [],
  places: { top: [], count: 0, dictations: 0, unknown: 0, prev_comparable: false },
  records: { best_day: null, longest: null, fastest: null },
  fillers: { top: [], said: 0, removed: 0 },
  vocabulary: { terms: 0, added_in_range: 0, used: [], suggestions: [] },
  speed: { measured: 0, median_ms: 0, p90_ms: 0, waits: new Array(11).fill(0), models: [], fallbacks: 0, cleanup_failures: 0, insert_failures: 0, smooth: 0 },
};

export const RANGE_OPTIONS: Array<{ value: InsightsRange; label: string }> = [
  { value: 7, label: '7 days' },
  { value: 30, label: '30 days' },
  { value: 90, label: '90 days' },
  { value: 0, label: 'All time' },
];
