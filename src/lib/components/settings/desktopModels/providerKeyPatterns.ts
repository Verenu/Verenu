import type { BuiltinProviderId } from '../builtinProviders';

/**
 * Marks that only the keys of one provider have. A key goes to that provider as soon as it is pasted, so a shape that
 * others share, such as "sk-" or 32 letters and digits, does not count.
 */
const PATTERNS: [BuiltinProviderId, RegExp][] = [
  ['openrouter', /^sk-or-/],
  ['openai', /^sk-(proj|svcacct|admin)-/],
  ['groq', /^gsk_/],
  ['google', /^(AIza|AQ\.)/],
  ['xai', /^xai-/],
];

/** The provider a pasted key comes from, or null when it does not say. */
export function providerOfKey(key: string): BuiltinProviderId | null {
  const text = key.trim();
  return PATTERNS.find(([, pattern]) => pattern.test(text))?.[0] ?? null;
}

/** Verenu reaches Anthropic through the longer list of providers. */
export const isAnthropicKey = (key: string) => key.trim().startsWith('sk-ant-');
