import { describe, expect, it } from 'vitest';
import type { CustomProvider } from '../../../customProviders.svelte';
import type { ProviderId, ProviderModelMap } from '../../../settings';
import { emptyProviderModelMap } from '../models';
import { automatic, candidates, hasChoice, isTouched, plan, readPicker, released, withBackup, withoutProvider, type PickerSettings, type Priority } from './picker';

const list = (step: 'transcription' | 'cleanup', providers: ProviderId[], extra: { known?: Record<string, string[]>; custom?: CustomProvider[]; prices?: Parameters<typeof candidates>[1]['prices'] } = {}) =>
  candidates(step, { providers, custom: extra.custom ?? [], known: { ...emptyProviderModelMap(), ...extra.known } as ProviderModelMap, prices: extra.prices });
const speech = (priority: Priority, providers: ProviderId[], options = {}) => plan('transcription', list('transcription', providers), automatic(priority), options);
const SYNC = 'assemblyai/universal-3-6-pro';
const RECORDED = 'assemblyai/assemblyai-stt-3-7';
const SERVER = 'custom:12345678-1234-4234-8234-123456789012' as const;
const server = (base_url: string): CustomProvider => ({
  id: SERVER, name: 'My server', protocol: 'openai', base_url, requires_key: false, supports_transcription: true, supports_cleanup: true,
  auth_header: null, extra_headers: {}, body_overrides: null, transcription_models: ['whisper-local'], cleanup_models: ['llama-local'],
});

describe('the first speech model', () => {
  const all: ProviderId[] = ['groq', 'google', 'assemblyai', 'openai', 'xai', 'openrouter'];

  it('follows the priority across every connected provider', () => {
    expect(speech('price', all)[0]).toBe('groq/whisper-large-v3-turbo');
    expect(speech('balanced', all)[0]).toBe('xai/grok-voice-transcribe-2.0');
    expect(speech('accuracy', all)[0]).toBe('xai/grok-voice-transcribe-2.0');
    expect(speech('balanced', ['groq', 'openai'])[0]).toBe('groq/whisper-large-v3');
    expect(speech('accuracy', ['groq', 'openai'])[0]).toBe('groq/whisper-large-v3');
  });

  it('never starts with a model that is held back, and does not use it as a backup', () => {
    for (const priority of ['price', 'balanced', 'accuracy'] as const) {
      expect(speech(priority, ['google'])).toEqual(['google/gemini-3.5-flash-lite']);
      expect(speech(priority, all)).not.toContain('google/gemini-3.5-transcribe');
    }
    expect(speech('accuracy', ['google'], { main: 'google/gemini-3.5-transcribe' })).toEqual(['google/gemini-3.5-transcribe', 'google/gemini-3.5-flash-lite']);
  });

  it('is Sync for someone who starts with AssemblyAI, unless price matters most', () => {
    expect(speech('balanced', ['assemblyai'])).toEqual([SYNC, 'assemblyai/universal-2', RECORDED]);
    expect(speech('accuracy', ['assemblyai'])[0]).toBe(SYNC);
    expect(speech('price', ['assemblyai'])[0]).toBe('assemblyai/universal-2');
    const off = withBackup('transcription', SYNC, false, automatic('accuracy'));
    expect(plan('transcription', list('transcription', ['assemblyai']), off)).toEqual([RECORDED, 'assemblyai/universal-2']);
  });

  it('says when the priority cannot change anything', () => {
    expect(hasChoice(list('transcription', ['groq']))).toBe(true);
    expect(hasChoice(list('transcription', ['google']))).toBe(false);
    expect(hasChoice(list('transcription', ['openai']))).toBe(false);
  });
});

describe('backups', () => {
  it('go from the cheapest to the most expensive, with this computer last', () => {
    expect(speech('accuracy', ['openai', 'assemblyai', 'groq'], { local: 'local/parakeet-v3' })).toEqual([
      'assemblyai/universal-3-6-pro', 'groq/whisper-large-v3-turbo', 'groq/whisper-large-v3', 'assemblyai/universal-2', 'assemblyai/assemblyai-stt-3-7', 'openai/gpt-transcribe', 'local/parakeet-v3',
    ]);
  });

  it('can be turned off and on one by one', () => {
    const models = list('transcription', ['groq', 'google']);
    const off = withBackup('transcription', 'groq/whisper-large-v3', false, automatic('price'));
    expect(plan('transcription', models, off)).toEqual(['groq/whisper-large-v3-turbo', 'google/gemini-3.5-flash-lite']);
    const on = withBackup('transcription', 'google/gemini-3.5-transcribe', true, off);
    expect(plan('transcription', models, on).slice(-1)[0]).toBe('google/gemini-3.5-transcribe');
    expect(isTouched(on)).toBe(true);
    const back = withBackup('transcription', 'google/gemini-3.5-transcribe', false, withBackup('transcription', 'groq/whisper-large-v3', true, on));
    expect(plan('transcription', models, back)).toEqual(plan('transcription', models, automatic('price')));
  });

  it('puts the strongest other model second when two are compared', () => {
    expect(speech('accuracy', ['groq', 'assemblyai', 'xai'], { compare: true }).slice(0, 2)).toEqual(['xai/grok-voice-transcribe-2.0', 'assemblyai/universal-3-6-pro']);
  });

  it('stay off the internet when a model on this computer was picked', () => {
    const models = list('transcription', ['groq']);
    expect(plan('transcription', models, automatic('price'), { main: 'local/parakeet-v3', local: 'local/parakeet-v3' })).toEqual(['local/parakeet-v3']);
    const asked = withBackup('transcription', 'groq/whisper-large-v3', true, automatic('price'));
    expect(plan('transcription', models, asked, { main: 'local/parakeet-v3' })).toEqual(['local/parakeet-v3', 'groq/whisper-large-v3']);
  });
});

describe('cleanup', () => {
  const first = (providers: ProviderId[]) => plan('cleanup', list('cleanup', providers), automatic('accuracy'));

  it('uses the cheapest recommended model whatever the priority is', () => {
    expect(first(['groq', 'google', 'openai', 'xai'])).toEqual(['openai/gpt-6-luna', 'google/gemini-3.5-flash-lite', 'xai/grok-4.3', 'groq/qwen/qwen3.8-27b']);
  });

  it('leaves the cheapest open models as backups, and heavy models out', () => {
    expect(first(['openrouter'])).toEqual(['openrouter/openai/gpt-6-luna', 'openrouter/deepseek/deepseek-v4.1-flash-1214', 'openrouter/nvidia/nemotron-3.5-lightning']);
    expect(first(['openai'])).toEqual(['openai/gpt-6-luna']);
  });

  it('has nothing to offer for a provider that only does speech', () => {
    expect(first(['assemblyai'])).toEqual([]);
    expect(plan('cleanup', [], automatic('price'), { local: 'local/qwen2.5-1.5b-instruct' })).toEqual(['local/qwen2.5-1.5b-instruct']);
  });
});

describe('models added by hand', () => {
  it('wait to be asked for, then take their place by price', () => {
    const models = list('cleanup', ['openrouter', 'google'], {
      known: { openrouter: ['openai/gpt-6-luna', 'moonshotai/kimi-k3.2-flash', 'someone/unpriced'] },
      prices: { fetched_at: 0, rates: [{ model_id: 'moonshotai/kimi-k3.2-flash', prompt_usd_per_token: 3e-7, completion_usd_per_token: 1.1e-6 }] },
    });
    expect(models.filter(model => model.added).map(model => model.id)).toEqual(['openrouter/moonshotai/kimi-k3.2-flash', 'openrouter/someone/unpriced']);
    expect(plan('cleanup', models, automatic('price'))).not.toContain('openrouter/moonshotai/kimi-k3.2-flash');
    const settings = withBackup('cleanup', 'openrouter/someone/unpriced', true, withBackup('cleanup', 'openrouter/moonshotai/kimi-k3.2-flash', true, automatic('price')));
    const order = plan('cleanup', models, settings);
    expect(order[0]).toBe('openrouter/openai/gpt-6-luna');
    expect(order.slice(-3)).toEqual(['openrouter/moonshotai/kimi-k3.2-flash', 'google/gemini-3.5-flash-lite', 'openrouter/someone/unpriced']);
  });

  it('uses an own server when there is nothing else, and as a backup otherwise', () => {
    const custom = [server('http://localhost:8080/v1')];
    expect(plan('transcription', list('transcription', [SERVER], { custom }), automatic('accuracy'))).toEqual([`${SERVER}/whisper-local`]);
    expect(plan('transcription', list('transcription', ['groq', SERVER], { custom }), automatic('price'))).toEqual(['groq/whisper-large-v3-turbo', `${SERVER}/whisper-local`, 'groq/whisper-large-v3']);
    const away = [server('https://speech.example.com/v1')];
    expect(plan('transcription', list('transcription', ['groq', SERVER], { custom: away }), automatic('price')).slice(-1)[0]).toBe(`${SERVER}/whisper-local`);
  });
});

describe('settings from before the picker', () => {
  const lists = (providers: ProviderId[]) => ({ transcription: list('transcription', providers), cleanup: list('cleanup', providers) });
  const read = (providers: ProviderId[], transcription: string[], cleanup: string[], saved: PickerSettings | null = null) =>
    readPicker(saved, { transcription, cleanup }, lists(providers));

  it('becomes automatic where the picker would start with the same model', () => {
    const picker = read(['groq'], ['groq/whisper-large-v3-turbo'], ['groq/qwen/qwen3.8-27b']);
    expect(picker).toEqual(automatic('price'));
    expect(read(['groq'], ['groq/whisper-large-v3'], ['groq/qwen/qwen3.8-27b']).priority).toBe('balanced');
  });

  it('does not take a renamed speech model for a choice made somewhere else', () => {
    const [old, now] = ['assemblyai/universal-3-5-pro', 'assemblyai/assemblyai-stt-3-7'];
    const order = (main: string) => [main, 'groq/whisper-large-v3-turbo', 'groq/whisper-large-v3', 'assemblyai/universal-2'];
    const cleanup = ['groq/qwen/qwen3.8-27b'];
    const saved = { ...automatic('accuracy'), saved: { transcription: order(old), cleanup } };
    expect(read(['groq', 'assemblyai'], order(now), cleanup, saved)).toEqual({ ...automatic('accuracy'), off: { transcription: [SYNC], cleanup: [] }, saved: { transcription: order(now), cleanup } });
    const backup = { ...automatic('price'), on: { transcription: [old], cleanup: [] }, off: { transcription: ['groq/whisper-large-v3'], cleanup: [] }, saved: { transcription: ['groq/whisper-large-v3-turbo', old], cleanup } };
    expect(read(['groq', 'assemblyai'], ['groq/whisper-large-v3-turbo', now], cleanup, backup)).toEqual({ ...backup, on: { transcription: [now], cleanup: [] }, off: { transcription: ['groq/whisper-large-v3', SYNC], cleanup: [] }, saved: { transcription: ['groq/whisper-large-v3-turbo', now], cleanup } });
  });

  it('never moves anyone from AssemblyAI-STT-3.7 to Sync, which costs more', () => {
    const cleanup = ['groq/qwen/qwen3.8-27b'];
    const providers: ProviderId[] = ['groq', 'assemblyai'];
    const chain = [RECORDED, 'groq/whisper-large-v3-turbo', 'groq/whisper-large-v3', 'assemblyai/universal-2'];
    const compared = ['groq/whisper-large-v3-turbo', RECORDED, 'groq/whisper-large-v3', 'assemblyai/universal-2'];
    for (const [order, priority, compare] of [[chain, 'accuracy', false], [compared, 'price', true]] as const) {
      for (const saved of [null, { ...automatic(priority), saved: { transcription: [...order], cleanup } }]) {
        const picker = readPicker(saved, { transcription: [...order], cleanup }, lists(providers), compare);
        expect(picker.picked).toEqual([]);
        expect(picker.priority).toBe(priority);
        expect(plan('transcription', lists(providers).transcription, picker, { compare })).toEqual(order);
        // Going back to automatic is asking for it.
        expect(plan('transcription', lists(providers).transcription, released('transcription', picker), { compare })).toContain(SYNC);
      }
    }
    const byHand = { ...automatic('accuracy'), picked: ['transcription' as const], saved: { transcription: [RECORDED], cleanup } };
    expect(plan('transcription', lists(['assemblyai']).transcription, read(['assemblyai'], [RECORDED], cleanup, byHand), { main: RECORDED })).not.toContain(SYNC);
  });

  it('keeps any other order exactly as it was', () => {
    const providers: ProviderId[] = ['groq', 'google', 'openai'];
    const chains = { transcription: ['openai/gpt-transcribe', 'google/gemini-3.5-transcribe', 'groq/whisper-large-v3'], cleanup: ['groq/qwen/qwen3.8-27b'] };
    const picker = read(providers, chains.transcription, chains.cleanup);
    expect(picker.picked).toEqual(['transcription', 'cleanup']);
    for (const step of ['transcription', 'cleanup'] as const) {
      expect(plan(step, lists(providers)[step], picker, { main: chains[step][0] }).sort()).toEqual([...chains[step]].sort());
    }
  });

  it('never brings in a provider that was not used before', () => {
    const picker = read(['groq', 'openai'], ['groq/whisper-large-v3'], ['groq/qwen/qwen3.8-27b']);
    expect(picker.picked).toEqual(['transcription', 'cleanup']);
    expect(plan('transcription', lists(['groq', 'openai']).transcription, picker, { main: 'groq/whisper-large-v3' })).toEqual(['groq/whisper-large-v3']);
  });

  it('stays automatic when nothing is connected yet, and keeps a choice for this computer', () => {
    expect(read([], ['groq/whisper-large-v3-turbo'], ['groq/qwen/qwen3.8-27b'])).toEqual(automatic('balanced'));
    expect(read(['groq'], ['local/parakeet-v3'], ['local/qwen2.5-3b-instruct']).picked).toEqual(['transcription', 'cleanup']);
  });

  it('keeps the online backups of a model on this computer', () => {
    const chain = ['apple-intelligence/system', 'groq/qwen/qwen3.8-27b'];
    const picker = read(['groq'], ['groq/whisper-large-v3-turbo'], chain);
    expect(picker.picked).toEqual(['cleanup']);
    expect(plan('cleanup', lists(['groq']).cleanup, picker, { main: chain[0], local: chain[0] })).toEqual(chain);
  });

  it('stays as it was after something else on the page was saved', () => {
    const chains = { transcription: ['groq/whisper-large-v3'], cleanup: ['groq/qwen/qwen3.8-27b'] };
    const before = read(['groq'], chains.transcription, chains.cleanup);
    // The picker has not put either step in order, so it saves none.
    expect(before.saved).toEqual({ transcription: [], cleanup: [] });
    expect(read(['groq'], chains.transcription, chains.cleanup, before)).toEqual(before);
    const other = read(['groq', 'openai'], chains.transcription, chains.cleanup, { ...before, saved: { transcription: [], cleanup: chains.cleanup } });
    expect(other.picked).toEqual(['transcription']);
    expect(other.saved.transcription).toEqual([]);
    expect(read(['groq'], chains.transcription, chains.cleanup, other).picked).toEqual([]);
  });

  it('notices an order that was changed somewhere else', () => {
    const saved = { ...automatic('price'), saved: { transcription: ['groq/whisper-large-v3-turbo', 'groq/whisper-large-v3'], cleanup: ['groq/qwen/qwen3.8-27b'] } };
    const chain = ['groq/whisper-large-v3-turbo', 'groq/whisper-large-v3'];
    expect(read(['groq'], [...chain, 'local/parakeet-v3'], ['groq/qwen/qwen3.8-27b'], saved)).toEqual(saved);
    const changed = read(['groq'], ['groq/whisper-large-v3'], ['groq/qwen/qwen3.8-27b'], saved);
    expect(changed.picked).toEqual(['transcription']);
    expect(changed.off.transcription).toEqual(['groq/whisper-large-v3-turbo']);
  });
});

it('forgets the choices for a provider that is gone', () => {
  const settings = withBackup('cleanup', 'openai/gpt-6.1-terra', true, withBackup('transcription', 'groq/whisper-large-v3', false, automatic('price')));
  expect(withoutProvider('groq', settings).off.transcription).toEqual([]);
  expect(withoutProvider('groq', settings).on.cleanup).toEqual(['openai/gpt-6.1-terra']);
});

describe('handing a step back to the picker', () => {
  it('forgets the pick and every backup that was switched by hand, for that step only', () => {
    const chains = { transcription: ['openai/gpt-transcribe'], cleanup: ['openai/gpt-6.1-terra'] };
    const models = list('transcription', ['groq', 'openai']);
    const taken = readPicker(null, chains, { transcription: models, cleanup: list('cleanup', ['groq', 'openai']) });
    expect(plan('transcription', models, taken, { main: chains.transcription[0] })).toEqual(chains.transcription);
    const back = released('transcription', taken);
    expect(plan('transcription', models, back)).toEqual(plan('transcription', models, automatic('balanced')));
    expect(back.picked).toEqual(['cleanup']);
    expect(back.off.cleanup).toEqual(taken.off.cleanup);
  });
});
