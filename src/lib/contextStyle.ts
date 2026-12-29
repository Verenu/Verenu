import type { Context } from './stores';
import { usesTone } from './styleExamples';

/** The app-wide defaults, set on the Style page. */
export type StyleDefaults = { cleanup: string; tone: string; formatting: boolean; send: boolean };

type StyleFields = Pick<Context, 'cleanup_intensity' | 'tone' | 'contextual_formatting_override' | 'contextual_formatting_disabled' | 'send_phrase_override'>;

const set = (value: string | null | undefined) => value?.trim() || null;

/** Null means the value comes from Everywhere. The backend stores this one as "disabled". */
export function formattingChoice(context: StyleFields): boolean | null {
  const disabled = context.contextual_formatting_override ?? (context.contextual_formatting_disabled ? true : null);
  return disabled === null ? null : !disabled;
}

/**
 * What dictation outside every group uses. A value saved on Everywhere itself (older versions did this)
 * still wins over the Style page default, the same as in src-tauri/src/pipeline/stages_style.rs.
 */
export function everywhereStyle(everywhere: StyleFields | null, defaults: StyleDefaults): StyleDefaults {
  if (!everywhere) return defaults;
  return {
    cleanup: set(everywhere.cleanup_intensity) ?? defaults.cleanup,
    tone: set(everywhere.tone) ?? defaults.tone,
    formatting: formattingChoice(everywhere) ?? defaults.formatting,
    send: everywhere.send_phrase_override ?? defaults.send,
  };
}

/** What a group ends up using, and which parts it sets itself. */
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

/** Whether the tone and custom instructions have any effect at this cleanup level. */
export const readsInstructions = usesTone;
