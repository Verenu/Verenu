import type { ProviderId } from '../../settings';
import type { BuiltinProviderId } from './builtinProviders';

/** What someone needs to know before they pick a service: what it costs, where their voice goes, and how to connect. */
export type ProviderFacts = {
  /** Shown next to the name. */
  cost: string;
  /** `free` can be started without a payment method, `credit` starts on a gift, `paid` bills from the first use. */
  billing: 'free' | 'credit' | 'paid';
  costDetail: string;
  privacy: string;
  /** Host shown on the button that opens the key page. */
  site: string;
  /** What to do on that page. */
  steps: string[];
};

const SHOWN_ONCE = 'Copy the key. It is shown only once.';

/** Prices were checked in December 2026. Services change them, so the text says "about". */
export const PROVIDER_FACTS: Record<BuiltinProviderId, ProviderFacts> = {
  groq: {
    cost: 'Generous free quota',
    billing: 'free',
    costDetail: 'The free plan needs no payment card and has a daily limit. After that, about $0.04 per hour of speech.',
    privacy: 'Your recordings and text go to Groq.',
    site: 'console.groq.com',
    steps: ['Sign in or make a free account', 'Choose "Create API Key" and give it any name', SHOWN_ONCE],
  },
  google: {
    cost: 'Free to start',
    billing: 'free',
    costDetail: 'The free plan needs no payment card and has a daily limit.',
    privacy: 'Your recordings and text go to Google. On the free plan, Google may use them to improve its products.',
    site: 'aistudio.google.com',
    steps: ['Sign in with a Google account and accept the terms', 'Choose "Create API key" and give it any name', 'Open the key and copy it'],
  },
  assemblyai: {
    cost: '$50 free credit',
    billing: 'credit',
    costDetail: 'New accounts get $50 of free credit. After that, about $0.30 per hour of speech with Universal-3.6 Pro (Sync). The slower models cost $0.15 to $0.21, plus $0.05 when a dictation sends vocabulary.',
    privacy: 'Your recordings and vocabulary go to AssemblyAI. It only turns speech into text.',
    site: 'assemblyai.com',
    steps: ['Sign in or make an account', 'Open "API Keys"', 'Copy your key'],
  },
  openai: {
    cost: 'About $0.27 an hour',
    billing: 'paid',
    costDetail: 'About $0.27 per hour of speech, billed by OpenAI. A ChatGPT subscription does not cover it.',
    privacy: 'Your recordings and text go to OpenAI.',
    site: 'platform.openai.com',
    steps: ['Sign in and add a payment method', 'Choose "Create new secret key" and give it any name', SHOWN_ONCE],
  },
  openrouter: {
    cost: 'Price per model',
    billing: 'paid',
    costDetail: 'One account for many companies\' models. Each model has its own price, billed by OpenRouter.',
    privacy: 'Your recordings and text go to OpenRouter, which passes them to the model you use.',
    site: 'openrouter.ai',
    steps: ['Sign in and add credit', 'Choose "Create key" and give it any name', SHOWN_ONCE],
  },
  xai: {
    cost: 'About $0.10 an hour',
    billing: 'paid',
    costDetail: 'About $0.10 per hour of speech, billed by xAI.',
    privacy: 'Your recordings and text go to xAI.',
    site: 'console.x.ai',
    steps: ['Sign in and add credit', 'Choose "Create API key" and give it any name', SHOWN_ONCE],
  },
};

/** The order people should read them in: the ones that cost nothing to try come first. */
export const PROVIDER_ORDER: BuiltinProviderId[] = ['groq', 'google', 'assemblyai', 'openai', 'xai', 'openrouter'];

export function providerFacts(id: ProviderId | string): ProviderFacts | null {
  return Object.prototype.hasOwnProperty.call(PROVIDER_FACTS, id) ? PROVIDER_FACTS[id as BuiltinProviderId] : null;
}

/** One plain sentence for a word most people have never needed. */
export const API_KEY_EXPLAINED = 'An API key is a long password that lets Verenu use your account with that company.';
export const KEY_NOTE = `${API_KEY_EXPLAINED} It is kept in this device's secure storage and never shown again.`;

export function formatModelSize(mb: number): string {
  return mb >= 1000 ? `${(mb / 1000).toFixed(1)} GB` : `${Math.round(mb)} MB`;
}
