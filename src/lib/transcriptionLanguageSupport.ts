import type { ProviderId } from './settings';
import type { TranscriptionLanguageCode } from './transcriptionLanguages';

export type LanguageSupportScope = 'all' | TranscriptionLanguageCode[];

const LOCAL_MODEL_LANGUAGES: Record<string, LanguageSupportScope> = {
  'fluid-parakeet-110m': ['en'],
  'fluid-parakeet-ja': ['ja'],
  'fluid-parakeet-ultra': ['bg', 'hr', 'cs', 'da', 'nl', 'en', 'et', 'fi', 'fr', 'de', 'el', 'hu', 'it', 'lv', 'lt', 'pl', 'pt', 'ro', 'sk', 'sl', 'es', 'sv', 'ru', 'uk'],
  'whisper-small': 'all',
  'whisper-large-v3-turbo': 'all',
  'parakeet-v3': [
    'bg', 'hr', 'cs', 'da', 'nl', 'en', 'et', 'fi', 'fr', 'de', 'el', 'hu', 'it', 'lv', 'lt',
    'pl', 'pt', 'ro', 'sk', 'sl', 'es', 'sv', 'ru', 'uk',
  ],
  'parakeet-v2': ['en'],
  'moonshine-base': ['en'],
  'moonshine-tiny': ['en'],
  'moonshine-small': ['en'],
  'moonshine-medium': ['en'],
  'sense-voice': ['zh', 'en', 'ja', 'ko'],
  'gigaam-v3': ['ru'],
  'canary-180m-flash': ['en', 'de', 'es', 'fr'],
  'canary-1b-v2': [
    'bg', 'hr', 'cs', 'da', 'nl', 'en', 'et', 'fi', 'fr', 'de', 'el', 'hu', 'it', 'lv', 'lt',
    'pl', 'pt', 'ro', 'sk', 'sl', 'es', 'sv', 'ru', 'uk',
  ],
  cohere: ['en', 'fr', 'de', 'it', 'es', 'pt', 'el', 'nl', 'pl', 'zh', 'ja', 'ko', 'vi', 'ar'],
};

/**
 * AssemblyAI-STT-3.7 knows 32 languages. Verenu lists Universal-2 with it in every request, which does the others.
 * Universal-3.6 Pro (Sync) knows the same 32, and the backend sends the others to 3.7. So every AssemblyAI model works for
 * every language Verenu offers.
 */
const CLOUD_PROVIDER_LANGUAGES: Record<
  'groq' | 'openai' | 'google' | 'assemblyai' | 'openrouter' | 'xai',
  LanguageSupportScope
> = {
  groq: 'all',
  openai: 'all',
  google: 'all',
  assemblyai: 'all',
  openrouter: 'all',
  xai: 'all',
};

export function getLanguageSupport(provider: ProviderId, modelId: string): LanguageSupportScope {
  if (provider === 'local') return LOCAL_MODEL_LANGUAGES[modelId] ?? 'all';
  if (provider.startsWith('custom:')) return 'all';
  return CLOUD_PROVIDER_LANGUAGES[provider as keyof typeof CLOUD_PROVIDER_LANGUAGES] ?? 'all';
}
