import {
  ALL_PROVIDER_IDS,
  migrateSpeechModelId,
  migrateCleanupModelId,
  migrateDeprecatedGroqCleanupModel,
  modelId,
  providerDisplayLabel,
  splitModelId,
} from './components/settings/models';
import { isCustomProviderId } from './customProviders.svelte';
import type { AppleIntelligenceAvailability } from './appleIntelligence.svelte';

export type ReadinessIssue = {
  task: 'transcription' | 'cleanup';
  message: string;
  section: 'keys' | 'models';
  action: string;
};

export type ReadinessCustomProvider = {
  id: string;
  name: string;
  requires_key: boolean;
  supports_transcription: boolean;
  supports_cleanup: boolean;
};

export type ReadinessInput = {
  transcriptionModel: string;
  cleanupModel: string;
  transcriptionFallbacks?: string[];
  cleanupFallbacks?: string[];
  cleanupEnabled: boolean;
  cleanupIntensity?: string | null;
  cleanupIntensityOverrideMayBeUsed?: boolean;
  cleanupOffContextMayBeUsed?: boolean;
  dualTranscriptionEnabled?: boolean;
  isOnline?: boolean;
  keys: Record<string, boolean>;
  speechModels: { id: string; is_downloaded: boolean }[];
  cleanupModels: { id: string; is_downloaded: boolean }[];
  cleanupEngineInstalled: boolean;
  customProviders?: ReadinessCustomProvider[];
  appleIntelligence?: AppleIntelligenceAvailability;
};

const CLOUD_PROVIDERS = new Set(['groq', 'openai', 'google', 'assemblyai', 'openrouter', 'xai']);

const DEFAULT_MODELS: Record<string, Partial<Record<ReadinessIssue['task'], string>>> = {
  local: { transcription: 'local/parakeet-v3', cleanup: 'local/gemma-4-e2b' },
  'apple-intelligence': { cleanup: 'apple-intelligence/system' },
  groq: { transcription: 'groq/whisper-large-v3-turbo', cleanup: 'groq/qwen/qwen3.8-27b' },
  openai: { transcription: 'openai/gpt-transcribe', cleanup: 'openai/gpt-6-luna' },
  google: { transcription: 'google/gemini-3.5-transcribe', cleanup: 'google/gemini-3.5-flash-lite' },
  // Has to match `default_transcription_model_for` in the backend, which keeps old settings on the cheaper model.
  assemblyai: { transcription: 'assemblyai/assemblyai-stt-3-7', cleanup: 'assemblyai/qwen/qwen3.8-27b' },
  openrouter: { transcription: 'openrouter/openai/whisper-large-v3', cleanup: 'openrouter/openai/gpt-6-luna' },
  xai: { transcription: 'xai/grok-voice-transcribe-2.0', cleanup: 'xai/grok-4.3' },
};

function parseConfiguredModel(value: string | null | undefined): string | null {
  if (!value?.trim()) return null;
  const slash = value.indexOf('/');
  if (slash <= 0) return null;
  const provider = value.slice(0, slash).trim().toLowerCase();
  const model = value.slice(slash + 1).trim();
  const parsed = splitModelId(`${provider}/${model}`);
  return parsed ? modelId(parsed.provider, parsed.model) : null;
}

export function readinessModel(
  task: ReadinessIssue['task'],
  selected: string | null,
  legacy: string | null,
  provider: string | null,
): string {
  const selectedModel = parseConfiguredModel(selected);
  if (selectedModel) return selectedModel;

  const legacyValue = legacy === null || legacy === '' ? DEFAULT_MODELS.groq[task]! : legacy;
  const legacyModel = parseConfiguredModel(legacyValue);
  if (legacyModel) return legacyModel;

  const source = provider?.trim().toLowerCase() || 'groq';
  const providerDefault = DEFAULT_MODELS[source]?.[task];
  if (providerDefault) return providerDefault;

  const groqDefault = splitModelId(DEFAULT_MODELS.groq[task]!)!;
  return modelId(source as typeof groqDefault.provider, groqDefault.model);
}

function reachableCleanupIntensities(
  contexts: ReadonlyArray<{ id: number; is_everywhere: boolean; cleanup_intensity?: string | null }>,
  appMappings: ReadonlyArray<{ cleanup_intensity?: string | null }>,
  assignments: ReadonlyArray<{ context_id: number | null }>,
): string[] {
  const reachable = new Set(assignments.map(assignment => assignment.context_id));
  const activeContexts = contexts.filter(context => context.is_everywhere || reachable.has(context.id));
  return [...activeContexts, ...appMappings]
    .map(({ cleanup_intensity }) => cleanup_intensity?.trim().toLowerCase() ?? '')
    .filter(Boolean);
}

export function hasCleanupIntensityOverride(
  contexts: ReadonlyArray<{ id: number; is_everywhere: boolean; cleanup_intensity?: string | null }> = [],
  appMappings: ReadonlyArray<{ cleanup_intensity?: string | null }> = [],
  assignments: ReadonlyArray<{ context_id: number | null }> = [],
): boolean {
  return reachableCleanupIntensities(contexts, appMappings, assignments)
    .some(intensity => intensity !== 'none' && intensity !== 'rules');
}

export function hasReachableOffCleanupOverride(
  contexts: ReadonlyArray<{ id: number; is_everywhere: boolean; cleanup_intensity?: string | null }> = [],
  appMappings: ReadonlyArray<{ cleanup_intensity?: string | null }> = [],
  assignments: ReadonlyArray<{ context_id: number | null }> = [],
): boolean {
  return reachableCleanupIntensities(contexts, appMappings, assignments).includes('none');
}

type ModelCandidateInput = Pick<ReadinessInput,
  'keys' | 'speechModels' | 'cleanupModels' | 'cleanupEngineInstalled' | 'customProviders' | 'appleIntelligence'>;

type DualTranscriptionInput = Pick<ReadinessInput,
  'dualTranscriptionEnabled' | 'transcriptionModel' | 'transcriptionFallbacks' | 'isOnline'> & ModelCandidateInput;

function normalizedTranscriptionModelChain(input: DualTranscriptionInput): string[] {
  const models = [input.transcriptionModel, ...(input.transcriptionFallbacks ?? [])]
    .map(value => migrateCandidate('transcription', value))
    .map(parseConfiguredModel)
    .filter((model): model is string => model !== null);
  return [...new Set(models)];
}

function dualTranscriptionMayNeedCleanup(input: DualTranscriptionInput): boolean {
  if (input.dualTranscriptionEnabled !== true) return false;
  return normalizedTranscriptionModelChain(input)
    .filter(model => input.isOnline !== false || model.startsWith('local/') || isCustomProviderId(model.slice(0, model.indexOf('/'))))
    .filter(model => evaluateModel('transcription', model, input).ready)
    .length > 1;
}

export function cleanupMayBeUsed(input: Pick<ReadinessInput,
  'cleanupEnabled' | 'cleanupIntensity' | 'cleanupIntensityOverrideMayBeUsed' | 'cleanupOffContextMayBeUsed'> & DualTranscriptionInput): boolean {
  const intensity = input.cleanupIntensity ?? 'medium';
  return input.cleanupEnabled && (
    (intensity !== 'none' && intensity !== 'rules') || input.cleanupIntensityOverrideMayBeUsed === true
      || ((intensity === 'none' || input.cleanupOffContextMayBeUsed === true) && dualTranscriptionMayNeedCleanup(input))
  );
}

type CandidateResult = { ready: true } | { ready: false; message: string; section: 'keys' | 'models' };

function evaluateModel(task: ReadinessIssue['task'], value: string, input: ModelCandidateInput): CandidateResult {
  const slash = value.indexOf('/');
  const provider = value.slice(0, slash);
  const id = value.slice(slash + 1).trim();
  const label = task === 'transcription' ? 'Speech recognition' : 'Optional cleanup';
  if (slash <= 0 || !id) {
    return { ready: false, message: label + ' needs a supported model.', section: 'models' };
  }

  if (provider === 'local') {
    const models = task === 'transcription' ? input.speechModels : input.cleanupModels;
    if (!models.some(model => model.id === id && model.is_downloaded)) {
      return { ready: false, message: label + ' model ' + id + ' is not installed.', section: 'models' };
    }
    if (task === 'cleanup' && !input.cleanupEngineInstalled) {
      return { ready: false, message: 'Optional cleanup needs its local engine.', section: 'models' };
    }
    return { ready: true };
  }
  if (provider === 'apple-intelligence') {
    if (task !== 'cleanup' || id !== 'system') {
      return { ready: false, message: 'Apple Intelligence supports its system cleanup model only.', section: 'models' };
    }
    return input.appleIntelligence?.available
      ? { ready: true }
      : { ready: false, message: input.appleIntelligence?.message ?? 'Apple Intelligence availability has not been checked.', section: 'models' };
  }

  const custom = input.customProviders?.find(item => item.id === provider);
  if (custom) {
    const supported = task === 'transcription' ? custom.supports_transcription : custom.supports_cleanup;
    if (!supported) {
      return { ready: false, message: custom.name + ' does not support ' + (task === 'transcription' ? 'speech recognition' : 'cleanup') + '.', section: 'models' };
    }
    if (custom.requires_key && !input.keys[provider]) {
      return { ready: false, message: label + ' needs an API key for ' + custom.name + '.', section: 'keys' };
    }
    return { ready: true };
  }

  if (!CLOUD_PROVIDERS.has(provider)) {
    return { ready: false, message: label + ' needs a supported model.', section: 'models' };
  }
  if (task === 'cleanup' && !supportsBuiltinCleanupModel(provider, id)) {
    return { ready: false, message: label + ' model ' + id + ' is not supported for cleanup.', section: 'models' };
  }
  if (!input.keys[provider]) {
    return { ready: false, message: label + ' needs an API key for ' + providerDisplayLabel(provider as (typeof ALL_PROVIDER_IDS)[number]) + '.', section: 'keys' };
  }
  return { ready: true };
}

/** The models of one task in the order they are tried, each with whether it can run now. */
export function modelChain(task: ReadinessIssue['task'], input: ReadinessInput): { id: string; ready: boolean; needsKey: boolean }[] {
  return candidatesFor(task, input).map(id => {
    const result = evaluateModel(task, id, input);
    return { id, ready: result.ready, needsKey: !result.ready && result.section === 'keys' };
  });
}

function supportsBuiltinCleanupModel(provider: string, rawModel: string): boolean {
  const model = rawModel.trim().toLowerCase();
  if (provider === 'assemblyai') return false;
  if (provider === 'local') return true;
  if (provider === 'google') {
    if (model === 'gemini-helium') return true;
    if (model.includes('gemini-3')) {
      return model.includes('gemini-3.5-flash-lite') || model.includes('gemini-3.5-flash');
    }
    return model.includes('gemini-2.5-flash') && !model.includes('gemini-2.5-pro');
  }

  if (['groq', 'openai', 'openrouter', 'xai'].includes(provider)) {
    if (model.includes('gpt-oss')) return false;
    if (provider === 'groq') {
      return !model.startsWith('qwen/qwen3') || model.startsWith('qwen/qwen3.6-') || model.startsWith('qwen/qwen3.8-');
    }
    if (provider === 'openrouter') {
      const separator = model.lastIndexOf('/');
      const bare = separator < 0 ? model : model.slice(separator + 1);
      const openAiOSeries = /^o\d/.test(bare);
      return model === 'openai/gpt-6-luna' || !(
        model.endsWith(':thinking') || bare.includes('-thinking') || bare.includes('reasoner') ||
        bare.includes('-r1') || openAiOSeries ||
        (bare.startsWith('gpt-5') && !bare.startsWith('gpt-5.1')) || bare.startsWith('gpt-6')
      );
    }
    if (provider === 'xai') {
      if (model === 'grok-4.3' || model.includes('non-reasoning')) return true;
      return !(
        model.includes('reasoning') || model.startsWith('grok-4') || model.startsWith('grok-3-mini')
      );
    }
    return ['gpt-6-luna', 'gpt-6.1-terra'].includes(model)
      || (!model.startsWith('o') && !model.startsWith('gpt-6')
        && !(model.startsWith('gpt-5') && !model.startsWith('gpt-5.1')));
  }

  return false;
}

function candidatesFor(task: ReadinessIssue['task'], input: ReadinessInput): string[] {
  const primary = task === 'transcription' ? input.transcriptionModel : input.cleanupModel;
  const fallbacks = task === 'transcription' ? input.transcriptionFallbacks : input.cleanupFallbacks;
  return [...new Set([primary, ...(fallbacks ?? [])].map(value => migrateCandidate(task, value)).filter(Boolean))];
}

function migrateCandidate(task: ReadinessIssue['task'], value: string): string {
  const normalized = value.trim();
  const slash = normalized.indexOf('/');
  if (slash <= 0) return normalized;

  const provider = normalized.slice(0, slash).trim().toLowerCase();
  const model = normalized.slice(slash + 1).trim();
  if (!model || (!ALL_PROVIDER_IDS.some(id => id === provider) && !isCustomProviderId(provider))) return normalized;
  if (task === 'cleanup') return migrateCleanupModelId(`${provider}/${model}`);
  if (provider === 'groq') return `${provider}/${migrateDeprecatedGroqCleanupModel(model)}`;
  return migrateSpeechModelId(`${provider}/${model}`);
}

export function dictationReadiness(input: ReadinessInput): ReadinessIssue[] {
  const issues: ReadinessIssue[] = [];
  for (const task of ['transcription', 'cleanup'] as const) {
    if (task === 'cleanup' && !cleanupMayBeUsed(input)) continue;
    const candidates = candidatesFor(task, input);
    const results = (candidates.length ? candidates : ['']).map(model => evaluateModel(task, model, input));
    if (results.some(result => result.ready)) continue;

    const label = task === 'transcription' ? 'Speech recognition' : 'Optional cleanup';
    const problems = [...new Set(results.filter((result): result is Extract<CandidateResult, { ready: false }> => !result.ready).map(result => result.message))];
    const section = results.some(result => result.ready === false && result.section === 'keys') ? 'keys' : 'models';
    const fusionMayNeedCleanup = task === 'cleanup' && input.cleanupEnabled &&
      input.cleanupIntensity === 'none' && dualTranscriptionMayNeedCleanup(input);
    const overrideMayNeedCleanup = task === 'cleanup' && input.cleanupEnabled &&
      input.cleanupIntensity === 'none' && input.cleanupIntensityOverrideMayBeUsed === true;
    const offContextFusionMayNeedCleanup = task === 'cleanup' && input.cleanupEnabled &&
      input.cleanupIntensity === 'rules' && input.cleanupOffContextMayBeUsed === true && dualTranscriptionMayNeedCleanup(input);
    const detail = problems.length === 1 ? problems[0] : label + ' has no ready configured model. ' + problems.join(' ');
    issues.push({
      task,
      message: overrideMayNeedCleanup
        ? 'A Context or app mapping may use cleanup. ' + detail
        : fusionMayNeedCleanup
          ? 'Transcript comparison may use cleanup when both speech results are available. ' + detail
          : offContextFusionMayNeedCleanup
            ? 'A Context set to Off may use cleanup to compare both speech results. ' + detail
            : detail,
      section,
      action: section === 'keys' ? 'Add API key' : 'Choose models',
    });
  }
  return issues;
}

export function hasReadyOfflineSpeech(input: ReadinessInput): boolean {
  return candidatesFor('transcription', input).some(model => {
    const provider = model.slice(0, model.indexOf('/'));
    const offlineCapable = provider === 'local' || input.customProviders?.some(custom => custom.id === provider) === true;
    return offlineCapable && evaluateModel('transcription', model, input).ready;
  });
}

export function hasCloudSpeechCandidate(input: ReadinessInput): boolean {
  return candidatesFor('transcription', input).some(model => {
    const provider = model.slice(0, model.indexOf('/'));
    return CLOUD_PROVIDERS.has(provider);
  });
}
