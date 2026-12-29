import type { InsightsProviderUsage } from './types';

type Rate =
  | { kind: 'audio'; usd_per_hour: number }
  | { kind: 'token'; usd_per_m_in: number; usd_per_m_out: number };

export interface PricingRate {
  model_id: string;
  prompt_usd_per_token: number;
  completion_usd_per_token: number;
}

export interface PricingSnapshot {
  fetched_at: number;
  rates: PricingRate[];
}

export const PRICING: Record<string, Rate> = {
  'whisper-large-v3-turbo': { kind: 'audio', usd_per_hour: 0.04 },
  'whisper-large-v3': { kind: 'audio', usd_per_hour: 0.111 },
  'distil-whisper-large-v3-en': { kind: 'audio', usd_per_hour: 0.02 },
  'gpt-transcribe': { kind: 'audio', usd_per_hour: 0.27 },
  'universal-3-6-pro': { kind: 'audio', usd_per_hour: 0.3 },
  // These two cost $0.05 more for a dictation that sends vocabulary, which history does not say.
  'assemblyai-stt-3-7': { kind: 'audio', usd_per_hour: 0.21 },
  'universal-2': { kind: 'audio', usd_per_hour: 0.15 },
  'whisper-1': { kind: 'audio', usd_per_hour: 0.36 },
  'gpt-4o-transcribe': { kind: 'audio', usd_per_hour: 0.36 },
  'gpt-4o-mini-transcribe': { kind: 'audio', usd_per_hour: 0.18 },

  'llama-3.3-70b-versatile': { kind: 'token', usd_per_m_in: 0.59, usd_per_m_out: 0.79 },
  'llama-3.1-8b-instant': { kind: 'token', usd_per_m_in: 0.05, usd_per_m_out: 0.08 },
  'gpt-oss-20b': { kind: 'token', usd_per_m_in: 0.17, usd_per_m_out: 0.36 },
  'gpt-oss-120b': { kind: 'token', usd_per_m_in: 0.33, usd_per_m_out: 0.71 },
  'qwen3.6-27b': { kind: 'token', usd_per_m_in: 0.60, usd_per_m_out: 3.00 },
  'qwen3.8-27b': { kind: 'token', usd_per_m_in: 0.80, usd_per_m_out: 4.00 },
  'gpt-4o-mini': { kind: 'token', usd_per_m_in: 0.15, usd_per_m_out: 0.6 },
  'gpt-4o': { kind: 'token', usd_per_m_in: 2.50, usd_per_m_out: 10.00 },
  'gpt-4.1': { kind: 'token', usd_per_m_in: 2.00, usd_per_m_out: 8.00 },
  'gpt-4.1-mini': { kind: 'token', usd_per_m_in: 0.40, usd_per_m_out: 1.60 },
  'gpt-5.1': { kind: 'token', usd_per_m_in: 1.25, usd_per_m_out: 10.00 },
  'gpt-6-luna': { kind: 'token', usd_per_m_in: 0.10, usd_per_m_out: 0.50 },
  'gpt-6.1-terra': { kind: 'token', usd_per_m_in: 1.00, usd_per_m_out: 5.00 },
  'gemini-helium': { kind: 'token', usd_per_m_in: 1.50, usd_per_m_out: 7.50 },
  'gemini-3.5-flash': { kind: 'token', usd_per_m_in: 1.50, usd_per_m_out: 7.50 },
  'gemini-3.5-flash-lite': { kind: 'token', usd_per_m_in: 0.30, usd_per_m_out: 2.50 },
  'gemini-2.5-flash': { kind: 'token', usd_per_m_in: 0.15, usd_per_m_out: 1.25 },
  'gemini-2.5-flash-lite': { kind: 'token', usd_per_m_in: 0.10, usd_per_m_out: 0.40 },
  'grok-4.3': { kind: 'token', usd_per_m_in: 1.25, usd_per_m_out: 2.50 },
};

const OPENROUTER_FALLBACK_PRICING: Record<string, Rate> = {
  'openai/gpt-4o-mini': { kind: 'token', usd_per_m_in: 0.15, usd_per_m_out: 0.60 },
  'openai/gpt-6-luna': { kind: 'token', usd_per_m_in: 0.10, usd_per_m_out: 0.50 },
  'deepseek/deepseek-v4.1-flash-1214': { kind: 'token', usd_per_m_in: 0.02, usd_per_m_out: 0.10 },
  'nvidia/nemotron-3.5-lightning': { kind: 'token', usd_per_m_in: 0.025, usd_per_m_out: 0.10 },
};

const TASK_OVERRIDES: Record<string, Rate> = {
  'gemini-3.5-transcribe#transcription': { kind: 'audio', usd_per_hour: 0.306 },
};

const CHARS_PER_TOKEN = 4;

function normalizeModelId(model: string | null | undefined): string {
  return String(model ?? '').trim().toLowerCase();
}

function shortModelId(model: string): string {
  return model.replace(/^.*\//, '');
}

function indexRates(snapshot: PricingSnapshot | null) {
  const rates = new Map<string, PricingRate>();
  snapshot?.rates.forEach((rate) => {
    const id = normalizeModelId(rate.model_id);
    if (!rates.has(id)) rates.set(id, rate);
  });
  return rates;
}

type RateIndex = ReturnType<typeof indexRates>;

function lookupOpenRouterRate(model: string, index: RateIndex): Rate | null {
  const id = model.replace(/^openrouter\//, '');
  const published = index.get(id);
  if (!published) return OPENROUTER_FALLBACK_PRICING[id] ?? null;
  return {
    kind: 'token',
    usd_per_m_in: published.prompt_usd_per_token * 1e6,
    usd_per_m_out: published.completion_usd_per_token * 1e6,
  };
}

function lookupRate(usage: InsightsProviderUsage, index: RateIndex): Rate | null {
  const model = normalizeModelId(usage.model);
  if (usage.provider === 'openrouter' && usage.task === 'cleanup') {
    return lookupOpenRouterRate(model, index);
  }
  const short = shortModelId(model);
  const key = usage.provider === 'openai' && usage.task === 'cleanup'
    ? short.replace(/^(gpt-4(?:o|\.1)(?:-mini)?)-\d{4}-\d{2}-\d{2}$/, '$1')
    : short;
  const task = String(usage.task ?? '').trim().toLowerCase();
  return TASK_OVERRIDES[`${key}#${task}`] ?? PRICING[key] ?? null;
}

function modelCost(usage: InsightsProviderUsage, index: RateIndex): number | null {
  if (usage.provider === 'apple-intelligence' && usage.task === 'cleanup'
    && normalizeModelId(usage.model) === 'system') return 0;
  const rate = lookupRate(usage, index);
  if (!rate) return null;
  if (rate.kind === 'audio') {
    return (usage.audio_ms / 3_600_000) * rate.usd_per_hour;
  }
  const inTokens = usage.input_chars / CHARS_PER_TOKEN;
  const outTokens = usage.output_chars / CHARS_PER_TOKEN;
  return (inTokens / 1e6) * rate.usd_per_m_in + (outTokens / 1e6) * rate.usd_per_m_out;
}

export interface CostRow extends InsightsProviderUsage {
  cost: number | null;
  share: number;
}

export interface CostSummary {
  rows: CostRow[];
  total: number;
  hasUnpriced: boolean;
}

export function estimateCost(providers: InsightsProviderUsage[], snapshot: PricingSnapshot | null = null): CostSummary {
  const index = indexRates(providers.some((usage) => usage.task !== 'transcription') ? snapshot : null);
  const priced = providers.map((usage) => ({ usage, cost: modelCost(usage, index) }));
  const total = priced.reduce((sum, p) => sum + (p.cost ?? 0), 0);

  const rows: CostRow[] = priced
    .map(({ usage, cost }) => ({
      ...usage,
      cost,
      share: cost !== null && total > 0 ? cost / total : 0,
    }))
    .sort((a, b) => (b.cost ?? -1) - (a.cost ?? -1));

  return { rows, total, hasUnpriced: priced.some((p) => p.cost === null) };
}
