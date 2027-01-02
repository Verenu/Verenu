import type { Context } from './stores';
import { usesTone } from './styleExamples';

export type StyleDefaults = { cleanup: string; tone: string; formatting: boolean; send: boolean };

type StyleFields = Pick<Context, 'cleanup_intensity' | 'tone' | 'contextual_formatting_override' | 'contextual_formatting_disabled' | 'send_phrase_override'>;

const set = (value: string | null | undefined) => value?.trim() || null;

export function formattingChoice(context: StyleFields): boolean | null {
  const disabled = context.contextual_formatting_override ?? (context.contextual_formatting_disabled ? true : null);
  return disabled === null ? null : !disabled;
}

export function everywhereStyle(everywhere: StyleFields | null, defaults: StyleDefaults): StyleDefaults {
  if (!everywhere) return defaults;
  return {
    cleanup: set(everywhere.cleanup_intensity) ?? defaults.cleanup,
    tone: set(everywhere.tone) ?? defaults.tone,
    formatting: formattingChoice(everywhere) ?? defaults.formatting,
    send: everywhere.send_phrase_override ?? defaults.send,
  };
}

export function groupStyle(group: StyleFields, inherited: StyleDefaults) {
  const cleanup = set(group.cleanup_intensity);
  const tone = set(group.tone);
  const formatting = formattingChoice(group);
  const send = group.send_phrase_override ?? null;
  return {
    cleanup: cleanup ?? inherited.cleanup,
    tone: tone ?? inherited.tone,
    formatting: formatting ?? inherited.formatting,
    send: send ?? inherited.send,
    own: { cleanup, tone, formatting, send },
  };
}

export const readsInstructions = usesTone;
