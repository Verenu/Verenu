import { splitModelId } from './models';

export type TaskUse = 'main' | 'backup' | null;
export type ProviderUse = { transcription: TaskUse; cleanup: TaskUse };

export type UsageSettings = {
  transcription_default_model?: string | null;
  transcription_fallback_models?: string[] | null;
  cleanup_default_model?: string | null;
  cleanup_fallback_models?: string[] | null;
  cleanup_enabled?: boolean | null;
  dual_transcription_enabled?: boolean | null;
  model_selection_mode?: string | null;
  transcription_model?: string | null;
  transcription_provider?: string | null;
  cleanup_model?: string | null;
  cleanup_provider?: string | null;
};

function provider(id: string | null | undefined): string | null {
  const slash = id?.indexOf('/') ?? -1;
  if (!id || slash <= 0) return null;
  return splitModelId(`${id.slice(0, slash).trim().toLowerCase()}${id.slice(slash)}`)?.provider ?? null;
}

function mainProvider(current: string | null | undefined, legacyModel: string | null | undefined, legacyProvider: string | null | undefined): string {
  return provider(current) ?? (legacyModel ? provider(legacyModel) ?? (legacyProvider || 'groq') : 'groq');
}

const onDevice = (id: string) => id === 'local' || id === 'apple-intelligence';

function running(task: 'transcription' | 'cleanup', settings: UsageSettings, savedOrder: boolean, cloud: number): number {
  const compared = task === 'transcription' && settings.dual_transcription_enabled === true ? 2 : 1;
  if (savedOrder || (task === 'transcription' && settings.model_selection_mode === 'quality')) return compared;
  return cloud;
}

function taskUse(target: string, task: 'transcription' | 'cleanup', settings: UsageSettings): TaskUse {
  const main = task === 'transcription'
    ? mainProvider(settings.transcription_default_model, settings.transcription_model, settings.transcription_provider)
    : mainProvider(settings.cleanup_default_model, settings.cleanup_model, settings.cleanup_provider);
  const fallbacks = (task === 'transcription' ? settings.transcription_fallback_models : settings.cleanup_fallback_models) ?? [];
  const chain = [main, ...fallbacks.map(provider).filter((id): id is string => id !== null)];
  const savedOrder = (settings.model_selection_mode ?? 'manual') === 'manual' || (task === 'cleanup' && main === 'apple-intelligence') || chain.every(onDevice);
  const ordered = savedOrder ? chain : chain.filter((id) => !onDevice(id));
  const position = ordered.indexOf(target);
  if (position === -1) return chain.includes(target) ? 'backup' : null;
  return position < running(task, settings, savedOrder, ordered.length) ? 'main' : 'backup';
}

export function providerUse(target: string, settings: UsageSettings): ProviderUse {
  return {
    transcription: taskUse(target, 'transcription', settings),
    cleanup: settings.cleanup_enabled === false ? null : taskUse(target, 'cleanup', settings),
  };
}

export function usageLevel(use: ProviderUse): 'main' | 'backup' | 'idle' {
  if (use.transcription === 'main' || use.cleanup === 'main') return 'main';
  return use.transcription === 'backup' || use.cleanup === 'backup' ? 'backup' : 'idle';
}
