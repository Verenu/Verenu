import type { CustomProvider } from '../../../customProviders.svelte';
import type { ProviderId, ProviderModelMap } from '../../../settings';
import type { PricingSnapshot } from '../../../views/insights/pricing';
import { isLoopback } from '../dictationRoute';
import { isCloudModel } from '../modelChoice';
import { CATALOG, migrateSpeechModelId, modelId, splitModelId, type TaskType } from '../models';

export const STEPS = ['transcription', 'cleanup'] as const satisfies TaskType[];
export type Priority = 'price' | 'balanced' | 'accuracy';
type PerStep = Record<TaskType, string[]>;

export type PickerSettings = {
  priority: Priority;
  picked: TaskType[];
  saved: PerStep;
  on: PerStep;
  off: PerStep;
};

export type Candidate = {
  id: string;
  provider: ProviderId;
  label: string;
  price: number;
  rank: number;
  good: boolean;
  leads: boolean;
  backup: boolean;
  behind?: string;
  added: boolean;
};

type Facts = { price: number; rank?: number; good?: boolean; leads?: false; backup?: false; behind?: string };
const SYNC = 'assemblyai/universal-3-6-pro';
const RECORDED = 'assemblyai/assemblyai-stt-3-7';
const HELD = { leads: false, backup: false } as const;
const cleanupPrice = (perMillionIn: number, perMillionOut: number) => perMillionIn * 0.04 + perMillionOut * 0.02;

/**
 * List prices from December 2026. Speech is in dollars per hour. They are never shown, because what a dictation costs
 * depends on what is said. The accuracy order comes from public benchmarks.
 */
const FACTS: Record<TaskType, Record<string, Facts>> = {
  transcription: {
    'groq/whisper-large-v3-turbo': { price: 0.04, rank: 7 },
    'groq/whisper-large-v3': { price: 0.111, rank: 5, good: true },
    'google/gemini-3.5-flash-lite': { price: 0.06, rank: 8 },
    'google/gemini-3.5-transcribe': { price: 0.306, rank: 2, good: true, ...HELD },
    'openai/gpt-transcribe': { price: 0.27, rank: 6, good: true },
    'xai/grok-voice-transcribe-2.0': { price: 0.1, rank: 1, good: true },
    'assemblyai/universal-2': { price: 0.15, rank: 9 },
    [RECORDED]: { price: 0.21, rank: 3, good: true, behind: SYNC },
    // The generation before 3.7, so it ranks behind it. It answers much faster.
    [SYNC]: { price: 0.3, rank: 4, good: true },
    'openrouter/openai/whisper-large-v3': { price: 0.115, rank: 5, good: true },
  },
  cleanup: {
    'groq/qwen/qwen3.8-27b': { price: cleanupPrice(0.8, 4) },
    'google/gemini-3.5-flash-lite': { price: cleanupPrice(0.3, 2.5) },
    'google/gemini-helium': { price: cleanupPrice(1.5, 7.5), ...HELD },
    'openai/gpt-6-luna': { price: cleanupPrice(0.1, 0.5) },
    'openai/gpt-6.1-terra': { price: cleanupPrice(1, 5), ...HELD },
    'xai/grok-4.3': { price: cleanupPrice(1.25, 2.5) },
    'openrouter/openai/gpt-6-luna': { price: cleanupPrice(0.1, 0.5) },
    'openrouter/deepseek/deepseek-v4.1-flash-1214': { price: cleanupPrice(0.02, 0.1), leads: false },
    'openrouter/nvidia/nemotron-3.5-lightning': { price: cleanupPrice(0.025, 0.1), leads: false },
  },
};
export type CandidateSource = {
  providers: ProviderId[];
  custom: CustomProvider[];
  known: ProviderModelMap;
  labels?: (provider: ProviderId, model: string) => string | undefined;
  prices?: PricingSnapshot | null;
};

export function candidates(step: TaskType, { providers, custom, known, labels, prices }: CandidateSource): Candidate[] {
  return providers.flatMap((provider): Candidate[] => {
    const own = custom.find(entry => entry.id === provider);
    if (own) {
      const models = step === 'transcription' ? own.supports_transcription && own.transcription_models : own.supports_cleanup && own.cleanup_models;
      return (models || []).map(model => ({
        id: modelId(provider, model), provider, label: model, price: isLoopback(own.base_url) ? 0 : Infinity, rank: Infinity,
        good: true, leads: false, backup: true, added: false,
      }));
    }
    const listed = CATALOG.filter(entry => entry.provider === provider && entry.tasks.includes(step)).map(({ id, label }) => {
      const facts = FACTS[step][modelId(provider, id)];
      return {
        id: modelId(provider, id), provider, label, price: facts?.price ?? Infinity, rank: facts?.rank ?? Infinity,
        good: facts?.good ?? step === 'cleanup', leads: facts !== undefined && facts.leads !== false, backup: facts?.backup !== false, behind: facts?.behind, added: false,
      };
    });
    const added = (known[provider] ?? []).filter(model => !listed.some(entry => entry.id === modelId(provider, model))).map(model => {
      const rate = step === 'cleanup' && provider === 'openrouter' ? prices?.rates.find(entry => entry.model_id === model) : undefined;
      return {
        id: modelId(provider, model), provider, label: labels?.(provider, model) ?? model, rank: Infinity,
        price: rate ? cleanupPrice(rate.prompt_usd_per_token * 1e6, rate.completion_usd_per_token * 1e6) : Infinity,
        good: true, ...HELD, added: true,
      };
    });
    return [...listed, ...added];
  });
}

const empty = (): PerStep => ({ transcription: [], cleanup: [] });
export const automatic = (priority: Priority): PickerSettings => ({ priority, picked: [], saved: empty(), on: empty(), off: empty() });
const byPrice = (list: Candidate[]) => [...list].sort((a, b) => (a.price === b.price ? 0 : a.price - b.price));

export function isBackup(step: TaskType, model: Pick<Candidate, 'id' | 'backup'>, settings: PickerSettings): boolean {
  return settings.on[step].includes(model.id) || (model.backup && !settings.off[step].includes(model.id));
}

export function withBackup(step: TaskType, id: string, use: boolean, settings: PickerSettings): PickerSettings {
  const [on, off] = [settings.on[step], settings.off[step]].map(ids => ids.filter(other => other !== id));
  return { ...settings, on: { ...settings.on, [step]: use ? [...on, id] : on }, off: { ...settings.off, [step]: use ? off : [...off, id] } };
}

function field(step: TaskType, list: Candidate[], settings: PickerSettings): Candidate[] {
  const sorted = byPrice(list);
  const backups = sorted.filter(model => isBackup(step, model, settings));
  return [backups.filter(model => model.leads), backups, sorted].find(models => models.length) ?? [];
}

export function hasChoice(list: Candidate[]): boolean {
  return list.filter(model => model.leads).length > 1;
}

function best(step: TaskType, list: Candidate[], settings: PickerSettings): Candidate | undefined {
  const models = field(step, list, settings);
  if (step === 'cleanup' || settings.priority === 'price') return models[0];
  return settings.priority === 'accuracy'
    ? models.reduce<Candidate | undefined>((top, model) => (top && top.rank <= model.rank ? top : model), undefined)
    : models.find(model => model.good) ?? models[0];
}

export type PlanOptions = {
  main?: string | null;
  local?: string | null;
  compare?: boolean;
};

export function plan(step: TaskType, list: Candidate[], settings: PickerSettings, { main, local, compare = false }: PlanOptions = {}): string[] {
  list = list.map(model => (list.some(other => other.id === model.behind && isBackup(step, other, settings)) ? { ...model, leads: false } : model));
  const first = main ?? best(step, list, settings)?.id ?? local;
  if (!first) return [];
  const backups = byPrice(list).filter(model => model.id !== first && (isCloudModel(first) ? isBackup(step, model, settings) : settings.on[step].includes(model.id)));
  if (compare && backups.length > 1) {
    const second = backups.reduce((top, model) => (Number(model.leads) - Number(top.leads) || top.rank - model.rank) > 0 ? model : top);
    backups.splice(backups.indexOf(second), 1);
    backups.unshift(second);
  }
  return [...new Set([first, ...backups.map(model => model.id), ...(local ? [local] : [])])];
}

const without = (chain: string[]) => chain.filter((id, index) => index === 0 || isCloudModel(id));
const sameOnline = (a: string[], b: string[]) => {
  const online = (chain: string[]) => [isCloudModel(chain[0] ?? ''), ...chain.filter(isCloudModel)].join('\n');
  return online(a) === online(b);
};

function adopt(step: TaskType, chain: string[], list: Candidate[], settings: PickerSettings): PickerSettings {
  const backups = chain.slice(1).filter(isCloudModel);
  const asked = (id: string) => !isCloudModel(chain[0] ?? '') || !list.find(model => model.id === id)?.backup;
  return {
    ...settings,
    picked: [...settings.picked.filter(other => other !== step), step],
    on: { ...settings.on, [step]: backups.filter(asked) },
    off: { ...settings.off, [step]: list.filter(model => model.backup && !chain.includes(model.id)).map(model => model.id) },
  };
}

type Chains = Record<TaskType, string[]>;
type Lists = Record<TaskType, Candidate[]>;

function withCurrentNames(settings: PickerSettings): PickerSettings {
  const rename = (ids: PerStep): PerStep => ({ ...ids, transcription: [...new Set(ids.transcription.map(migrateSpeechModelId))] });
  return { ...settings, saved: rename(settings.saved), on: rename(settings.on), off: rename(settings.off) };
}

function withoutNewSync(chain: string[], settings: PickerSettings): PickerSettings {
  const { transcription } = settings.off;
  if (!chain.includes(RECORDED) || chain.includes(SYNC) || transcription.includes(SYNC)) return settings;
  return { ...settings, off: { ...settings.off, transcription: [...transcription, SYNC] } };
}

export function readPicker(saved: PickerSettings | null | undefined, chains: Chains, lists: Lists, compare = false): PickerSettings {
  const known = saved ? withCurrentNames(saved) : automatic('balanced');
  const isNew = (step: TaskType) => !known.saved[step].length;
  const matches = (step: TaskType, priority: Priority) => {
    const next = plan(step, lists[step], withoutNewSync(chains.transcription, automatic(priority)), { compare: compare && step === 'transcription' });
    const providers = new Set(chains[step].map(id => splitModelId(id)?.provider));
    return next[0] === chains[step][0] && without(chains[step]).every(id => next.includes(id)) && next.every(id => providers.has(splitModelId(id)?.provider));
  };
  const priority = isNew('transcription') ? [known.priority, ...(['balanced', 'price', 'accuracy'] as const)].find(level => matches('transcription', level)) : undefined;
  const read = STEPS.reduce((settings, step) => {
    const own = isNew(step)
      ? (lists[step].length > 0 || !isCloudModel(chains[step][0] ?? '')) && !(step === 'transcription' ? priority : matches(step, 'balanced'))
      : !sameOnline(known.saved[step], chains[step]);
    return own ? adopt(step, chains[step], lists[step], settings) : isNew(step) ? released(step, settings) : settings;
  }, { ...known, priority: priority ?? known.priority });
  return withoutNewSync(chains.transcription, read);
}

export function released(step: TaskType, settings: PickerSettings): PickerSettings {
  return { ...settings, picked: settings.picked.filter(other => other !== step), on: { ...settings.on, [step]: [] }, off: { ...settings.off, [step]: [] } };
}

export function isTouched(settings: PickerSettings): boolean {
  return settings.picked.length > 0 || STEPS.some(step => settings.on[step].length > 0 || settings.off[step].length > 0);
}

export function withoutProvider(provider: string, settings: PickerSettings): PickerSettings {
  const keep = (ids: PerStep): PerStep => ({ transcription: ids.transcription.filter(id => !id.startsWith(`${provider}/`)), cleanup: ids.cleanup.filter(id => !id.startsWith(`${provider}/`)) });
  return { ...settings, on: keep(settings.on), off: keep(settings.off) };
}
