import type { currentProblems, dictationHealth } from '../dictationHealthStore.svelte';
import { providerDisplayLabel, splitModelId } from '../components/settings/models';
import type { ProviderId } from '../settings';

type Input = typeof dictationHealth.input;
type Problem = ReturnType<typeof currentProblems>[number] | null;

export const voiceName = (provider: ProviderId): string => (provider === 'local' ? 'This phone' : providerDisplayLabel(provider));

/** Every service that is ready to hear a dictation, in the order they are tried. */
export function voiceServices(input: Input): ProviderId[] {
  if (!input) return [];
  const runs = (model: string): ProviderId | null => {
    const parsed = splitModelId(model);
    if (!parsed) return null;
    if (parsed.provider === 'local') return input.speechModels.some((item) => item.id === parsed.model && item.is_downloaded) ? 'local' : null;
    const custom = input.customProviders?.find((item) => item.id === parsed.provider);
    return input.keys[parsed.provider] || custom?.requires_key === false ? parsed.provider : null;
  };
  return [...new Set([input.transcriptionModel, ...(input.transcriptionFallbacks ?? [])].map(runs).filter((id): id is ProviderId => id !== null))];
}

/** What happens to your voice right now, in one or two short sentences. */
export function voiceSentence(input: Input, problem: Problem, mode: string): string {
  if (!input) return '';
  if (problem?.level === 'blocked') return problem.title.replace(/\.?$/, '.');
  const services = voiceServices(input);
  if (!services.length) return 'Nothing is chosen to write your words yet.';
  const [main, ...others] = services.map(voiceName);
  if (others.length && input.dualTranscriptionEnabled) return `${main} and ${others[0]} both listen, and the better result is kept.`;
  if (others.length && (mode === 'fastest' || mode === 'balanced')) return `${main} or ${others[0]} writes your words, whichever is faster.`;
  return `${main} writes your words.${others.length ? ` ${others[0]} steps in if ${services[0] === 'local' ? 'that fails' : 'it is down'}.` : ''}`;
}
