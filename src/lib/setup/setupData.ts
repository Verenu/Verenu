import type { AppearanceMode, CleanupIntensity, ToneId } from '../settings';

export type GuideProviderId = 'groq' | 'openai' | 'google';

export type ProviderGuideStep = { caption: string; alt: string };
export type ProviderGuide = { url: string; steps: ProviderGuideStep[] };

export const providerGuides: Record<GuideProviderId, ProviderGuide> = {
  groq: {
    url: 'console.groq.com/keys',
    steps: [
      { caption: 'Sign in to Groq', alt: 'Groq sign-in page with the sign-in action highlighted' },
      { caption: 'Open API Keys and choose "Create API Key"', alt: 'Groq API Keys page with the Create API Key button highlighted' },
      { caption: 'Name the key, then submit', alt: 'Groq key creation dialog with the name field and Submit button highlighted' },
      { caption: 'Copy the key now; Groq shows it once', alt: 'Groq key confirmation dialog with the Copy button highlighted' },
    ],
  },
  openai: {
    url: 'platform.openai.com/api-keys',
    steps: [
      { caption: 'Sign in to the OpenAI platform', alt: 'OpenAI platform sign-in page with the sign-in form highlighted' },
      { caption: 'Choose "Create an API key"', alt: 'OpenAI platform home page with Create an API key highlighted' },
      { caption: 'Name it, then create the secret key', alt: 'OpenAI key creation dialog with the name field and Create secret key button highlighted' },
      { caption: 'Copy the key now; it is shown once', alt: 'OpenAI key confirmation dialog with the Copy button highlighted' },
    ],
  },
  google: {
    url: 'aistudio.google.com/app/apikey',
    steps: [
      { caption: 'Accept the terms and continue', alt: 'Google AI Studio terms page with Continue highlighted' },
      { caption: 'Open API Keys and choose "Create API key"', alt: 'Google AI Studio API Keys page with Create API key highlighted' },
      { caption: 'Name it, then create the key', alt: 'Google AI Studio key creation dialog with the name field and Create key highlighted' },
      { caption: 'Open the key and choose "Copy key"', alt: 'Google AI Studio key details with Copy key highlighted and sensitive fields redacted' },
    ],
  },
};

type CleanupCard = { id: CleanupIntensity; name: string; desc: string };

export const cleanupCards: CleanupCard[] = [
  { id: 'none', name: 'Off', desc: 'Keep your words exactly as transcribed.' },
  { id: 'light', name: 'Light', desc: 'Remove speech artifacts and fix basics. Keep wording, order, and structure.' },
  { id: 'medium', name: 'Medium', desc: 'Improve flow and remove redundancy while preserving every distinct detail.' },
  { id: 'high', name: 'Strong', desc: 'Rewrite concisely while preserving facts, constraints, qualifiers, and emphasis.' },
];

type ToneCard = { id: ToneId; name: string; desc: string };

export const toneCards: ToneCard[] = [
  { id: 'very_casual', name: 'Very casual', desc: 'Mostly lowercase, minimal readable punctuation, and preserved emphasis' },
  { id: 'casual', name: 'Casual', desc: 'Contractions, normal casing, and the speaker’s casual voice' },
  { id: 'formal', name: 'Formal', desc: 'Professional wording without added greetings or politeness' },
];

const SAMPLE_RAW = 'um so like i think we should um ship it tomorrow maybe';

const cleanupPreview: Record<CleanupCard['id'], string> = {
  rules: 'So like i think we should ship it tomorrow maybe',
  none: 'um so like i think we should um ship it tomorrow maybe',
  light: 'I think we should ship it tomorrow maybe',
  medium: 'I think we should ship it tomorrow, maybe.',
  high: 'We should ship it tomorrow.',
};

const tonePreview: Record<ToneCard['id'], (base: string) => string> = {
  casual: (base) => base.charAt(0).toUpperCase() + base.slice(1),
  formal: (base) => {
    const sentence = `${base.charAt(0).toUpperCase()}${base.slice(1)}`;
    return `${sentence.replace(/[.!?]+$/, '')}.`;
  },
  very_casual: (base) => base.toLowerCase().replace(/[.!?]+$/, ''),
};

export function writingStylePreview(intensity: CleanupCard['id'], tone: ToneCard['id']): { before: string; after: string } {
  return { before: SAMPLE_RAW, after: intensity === 'rules' || intensity === 'none' ? cleanupPreview[intensity] : tonePreview[tone](cleanupPreview[intensity]) };
}

export const SETUP_APPEARANCE_MODE: AppearanceMode = 'system';

/** The speech and cleanup models someone gets with their own key, or for cleanup, on this device. */
export function setupDefaultModels(provider: string) {
  return provider === 'local'
    ? { transcriptionDefaultModel: 'local/parakeet-v3', cleanupDefaultModel: 'local/qwen2.5-3b-instruct' }
    : provider === 'openai'
      ? { transcriptionDefaultModel: 'openai/gpt-4o-transcribe', cleanupDefaultModel: 'openai/gpt-6-luna' }
      : provider === 'google'
        ? { transcriptionDefaultModel: 'google/gemini-3.5-transcribe', cleanupDefaultModel: 'google/gemini-3.5-flash-lite' }
        : { transcriptionDefaultModel: 'groq/whisper-large-v3-turbo', cleanupDefaultModel: 'groq/qwen/qwen3.8-27b' };
}
