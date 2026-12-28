import type { BuiltinProviderId } from '../builtinProviders';

/** How the keys of each provider start. The OpenRouter one comes first, because an OpenAI key starts the same way. */
const PATTERNS: [BuiltinProviderId, RegExp][] = [
  ['openrouter', /^sk-or-/],
  ['openai', /^sk-/],
  ['groq', /^gsk_/],
  ['google', /^(AIza|AQ\.)/],
  ['xai', /^xai-/],
  ['assemblyai', /^[0-9a-f]{32}$/],
];

/** The provider a pasted key comes from, or null when it does not say. */
export function providerOfKey(key: string): BuiltinProviderId | null {
  const text = key.trim();
  // Anthropic keys look like OpenAI ones, and Verenu reaches Anthropic through the longer list.
  if (/^sk-ant-/.test(text)) return null;
  return PATTERNS.find(([, pattern]) => pattern.test(text))?.[0] ?? null;
}
