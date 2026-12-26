import { dictationReadiness, type ReadinessCustomProvider } from '../dictationReadiness';
import { getLanguageSupport } from '../transcriptionLanguageSupport';
import type { LocalSttModelInfo, LocalTranscriptionState } from '../tauri';

export type DownloadStage = 'downloading' | 'verifying' | 'extracting';

export type TryItReadiness =
  | { kind: 'ready' }
  | { kind: 'checking' }
  | { kind: 'needs-key'; provider: string }
  | { kind: 'key-rejected'; provider: string }
  | { kind: 'needs-model' }
  | { kind: 'unsupported-language'; modelId: string }
  | { kind: 'needs-download'; modelId: string }
  | { kind: 'downloading'; modelId: string }
  | { kind: 'download-failed'; modelId: string; error: string };

export type TryItReadinessInput = {
  transcriptionModel: string;
  transcriptionFallbacks?: string[];
  language: string;
  keys: Record<string, boolean>;
  /** Provider whose saved key was checked and refused during this setup run. */
  rejectedKeyProvider?: string | null;
  speechModels: Pick<LocalSttModelInfo, 'id' | 'is_downloaded' | 'is_downloading' | 'install_kind'>[];
  /** False until the installed-model list has been read at least once. */
  speechModelsLoaded: boolean;
  transcriptionState: Pick<LocalTranscriptionState, 'is_downloading' | 'downloading_model_id'>;
  downloadErrors: Record<string, string | undefined>;
  customProviders?: ReadinessCustomProvider[];
};

function split(value: string): { provider: string; model: string } {
  const slash = value.indexOf('/');
  return slash < 0 ? { provider: value, model: '' } : { provider: value.slice(0, slash), model: value.slice(slash + 1) };
}

export function understandsLanguage(modelId: string, language: string): boolean {
  const { provider, model } = split(modelId);
  if (provider !== 'local') return true;
  const support = getLanguageSupport('local', model);
  return support === 'all' || support.some(code => code === language);
}

/**
 * Whether a recording made now could become text, and if not, the one thing
 * that is missing. Cleanup is ignored: a failed cleanup still inserts text.
 */
export function tryItReadiness(input: TryItReadinessInput): TryItReadiness {
  const rejected = input.rejectedKeyProvider ?? null;
  const keys = rejected ? { ...input.keys, [rejected]: false } : input.keys;
  const fallbacks = (input.transcriptionFallbacks ?? []).filter(id => understandsLanguage(id, input.language));
  const candidates = [input.transcriptionModel, ...fallbacks];
  const issue = dictationReadiness({
    transcriptionModel: input.transcriptionModel,
    transcriptionFallbacks: fallbacks,
    cleanupModel: '',
    cleanupEnabled: false,
    keys,
    // The system downloads and manages its own speech models.
    speechModels: input.speechModels.map(model => ({
      id: model.id,
      is_downloaded: model.is_downloaded || model.install_kind === 'system_managed',
    })),
    cleanupModels: [],
    cleanupEngineInstalled: false,
    customProviders: input.customProviders,
  }).find(item => item.task === 'transcription');
  const { provider, model } = split(input.transcriptionModel);
  // An installed model is used even when it cannot understand the language.
  if (!understandsLanguage(input.transcriptionModel, input.language)
    && (issue || input.speechModels.some(item => item.id === model && item.is_downloaded))) {
    return { kind: 'unsupported-language', modelId: model };
  }
  if (!issue) return { kind: 'ready' };

  const localIds = candidates.map(split).filter(item => item.provider === 'local').map(item => item.model);
  if (localIds.length > 0 && !input.speechModelsLoaded) return { kind: 'checking' };

  const downloading = localIds.find(id =>
    input.speechModels.some(model => model.id === id && model.is_downloading)
    || (input.transcriptionState.is_downloading && input.transcriptionState.downloading_model_id === id));
  if (downloading) return { kind: 'downloading', modelId: downloading };

  if (provider === 'local') {
    // Any of these models would do, so a failure of the small one that comes first counts too.
    const failed = localIds.find(id => input.downloadErrors[id]);
    return failed ? { kind: 'download-failed', modelId: failed, error: input.downloadErrors[failed]! } : { kind: 'needs-download', modelId: model };
  }
  if (provider === rejected) return { kind: 'key-rejected', provider };
  return issue.section === 'keys' ? { kind: 'needs-key', provider } : { kind: 'needs-model' };
}
