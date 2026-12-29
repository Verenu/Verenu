import { describe, expect, it } from 'vitest';
import { estimateCost, type PricingSnapshot } from './pricing';
import { fmtUsd } from './helpers';

const usage = (model: string, task: 'cleanup' | 'transcription', input_chars = 0, output_chars = 0) => ({
  model,
  provider: 'google' as const,
  task,
  calls: 1,
  audio_ms: 0,
  input_chars,
  output_chars,
});

describe('Google provider cost estimates', () => {
  it('keeps Flash and Flash-Lite cleanup rates distinct', () => {
    const summary = estimateCost([
      usage('gemini-3.5-flash-lite', 'cleanup', 4_000_000, 4_000_000),
      usage('gemini-3.5-flash', 'cleanup', 4_000_000, 4_000_000),
    ]);

    expect(summary.rows[0].cost).toBeCloseTo(9, 8);
    expect(summary.rows[1].cost).toBeCloseTo(2.8, 8);
  });

  it('prices dedicated Gemini Transcribe as audio', () => {
    const summary = estimateCost([
      { ...usage('gemini-3.5-transcribe', 'transcription'), audio_ms: 3_600_000 },
    ]);

    expect(summary.rows[0].cost).toBeCloseTo(0.306, 8);
  });
});

it('prices each AssemblyAI model at its own rate', () => {
  const hour = (model: string) => ({ ...usage(model, 'transcription'), provider: 'assemblyai' as const, audio_ms: 3_600_000 });
  const summary = estimateCost([hour('universal-3-6-pro'), hour('assemblyai-stt-3-7'), hour('universal-2')]);
  expect(summary.rows.map(row => row.cost)).toEqual([0.3, 0.21, 0.15]);
  expect(summary.hasUnpriced).toBe(false);
});

const snapshot: PricingSnapshot = {
  fetched_at: 1,
  rates: [
    {
      model_id: 'qwen/qwen3.8-27b',
      prompt_usd_per_token: 0.00000042,
      completion_usd_per_token: 0.000003,
    },
  ],
};

describe('Insights pricing', () => {
  it('counts on-device Apple cleanup as zero cost even with a colliding published rate', () => {
    const summary = estimateCost([{
      ...usage('system', 'cleanup', 100, 80), provider: 'apple-intelligence',
    }], {
      fetched_at: 1,
      rates: [{ model_id: 'vendor/system', prompt_usd_per_token: 1, completion_usd_per_token: 1 }],
    });
    expect(summary.total).toBe(0);
    expect(summary.hasUnpriced).toBe(false);
    expect(summary.rows[0]).toMatchObject({ cost: 0, share: 0 });
  });

  it('keeps priced cloud recovery and unknown cloud rates distinct from Apple cleanup', () => {
    const apple = { ...usage('system', 'cleanup', 4_000_000), provider: 'apple-intelligence' as const };
    const summary = estimateCost([apple, usage('gpt-4o-mini', 'cleanup', 4_000_000)]);
    expect(summary.total).toBeCloseTo(0.15);
    expect(summary.hasUnpriced).toBe(false);
    expect(summary.rows[0]).toMatchObject({ model: 'gpt-4o-mini', share: 1 });
    expect(estimateCost([apple, usage('system', 'cleanup')]).hasUnpriced).toBe(true);
    expect(estimateCost([{ ...apple, model: 'unknown' }]).hasUnpriced).toBe(true);
    expect(estimateCost([{ ...apple, task: 'transcription' }]).hasUnpriced).toBe(true);
  });

  it('uses the exact OpenRouter slug and preserves first-match priority for duplicates', () => {
    const rates = [' Other/Example ', ' GOOGLE/EXAMPLE ', 'vendor/example', 'google/example']
      .map((model_id, i) => ({ model_id, prompt_usd_per_token: (i + 1) / 1e6, completion_usd_per_token: 0 }));
    const priced = (model: string, task: 'cleanup' | 'transcription' = 'cleanup') =>
      estimateCost([{ ...usage(model, task, 4_000_000), provider: 'openrouter' }], { fetched_at: 1, rates }).rows[0].cost;
    expect(priced(' vendor/EXAMPLE ')).toBe(3);
    expect(priced('google/example')).toBe(2);
    expect(priced('openrouter/google/example')).toBe(2);
    expect(priced('missing/example')).toBeNull();
    expect(estimateCost([{ ...usage('example', 'cleanup', 4_000_000), provider: 'groq' }],
      { fetched_at: 1, rates }).rows[0].cost).toBeNull();
    expect(priced('google/example', 'transcription')).toBeNull();
    expect(priced('missing')).toBeNull();
  });

  it('keeps direct and router prices distinct for the same model ID', () => {
    const qwen = usage('qwen/qwen3.8-27b', 'cleanup', 4_000_000, 4_000_000);
    const summary = estimateCost([
      { ...qwen, provider: 'groq' },
      { ...qwen, provider: 'openrouter' },
    ], snapshot);
    expect(summary.rows[0]).toMatchObject({ provider: 'groq', cost: 4.8 });
    expect(summary.rows[1].cost).toBeCloseTo(3.42);
    expect(summary.hasUnpriced).toBe(false);
  });

  it.each([
    ['openai', 'gpt-6-luna', 0.60],
    ['openai', 'gpt-6.1-terra', 6.00],
    ['google', 'gemini-helium', 9.00],
    ['xai', 'grok-4.3', 3.75],
    ['openrouter', 'openai/gpt-6-luna', 0.60],
    ['openrouter', 'deepseek/deepseek-v4.1-flash-1214', 0.12],
    ['openrouter', 'nvidia/nemotron-3.5-lightning', 0.125],
    ['openai', 'gpt-4.1-mini-2025-04-14', 2.00],
    ['openai', 'gpt-4o-mini-2024-07-18', 0.75],
    ['openai', 'gpt-5.1', 11.25],
    ['groq', 'openai/gpt-oss-120b', 1.04],
  ] as const)('prices %s %s with no network snapshot', (provider, model, price) => {
    const summary = estimateCost([{ ...usage(model, 'cleanup', 4_000_000, 4_000_000), provider }]);
    expect(summary.rows[0].cost).toBeCloseTo(price, 8);
  });

  it.each([
    ['gpt-transcribe', 0.27],
    ['gpt-4o-transcribe', 0.36],
    ['gpt-4o-mini-transcribe', 0.18],
    ['whisper-1', 0.36],
  ])('prices an hour of OpenAI %s', (model, price) => {
    const summary = estimateCost([{ ...usage(model, 'transcription'), provider: 'openai', audio_ms: 3_600_000 }]);
    expect(summary.rows[0].cost).toBeCloseTo(price, 8);
  });

  it('matches provider-qualified usage IDs without duplicating the provider', () => {
    const summary = estimateCost([{
      model: 'groq/llama-3.3-70b-versatile',
      provider: 'groq',
      task: 'cleanup',
      calls: 1,
      audio_ms: 0,
      input_chars: 1_000_000,
      output_chars: 1_000_000,
    }], {
      fetched_at: 1,
      rates: [{
        model_id: 'groq/llama-3.3-70b-versatile',
        prompt_usd_per_token: 0.00000059,
        completion_usd_per_token: 0.00000079,
      }],
    });

    expect(summary.rows[0].cost).toBeCloseTo(0.345);
    expect(summary.hasUnpriced).toBe(false);
  });

  it('keeps a real sub-cent estimate visible', () => {
    expect(fmtUsd(0.00123)).toBe('$0.00123');
    expect(fmtUsd(0.000001)).toBe('$0.0000010');
  });
});
