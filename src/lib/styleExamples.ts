import type { CleanupIntensity, ToneId } from './settings';

/** One spoken sentence, shown everywhere a cleanup level or tone is chosen so the choices compare at a glance. */
export const SPOKEN_EXAMPLE = "so um i was thinking like we should probably leave a bit earlier you know cause there's gonna be traffic i think";

export type AiCleanup = Extract<CleanupIntensity, 'light' | 'medium' | 'high'>;

export const CLEANUP_LEVELS: { id: Exclude<CleanupIntensity, 'rules'>; name: string; desc: string }[] = [
  { id: 'none', name: 'Off', desc: 'Keeps what you said, word for word.' },
  { id: 'light', name: 'Light', desc: 'Drops filler words and fixes basics.' },
  { id: 'medium', name: 'Medium', desc: 'Smooths sentences, cuts repeats.' },
  { id: 'high', name: 'Strong', desc: 'Rewrites it short and direct.' },
];

/** From loosest to strictest, so the list reads as a scale like the cleanup levels do. */
export const TONES: { id: ToneId; name: string; desc: string }[] = [
  { id: 'very_casual', name: 'Very casual', desc: 'Mostly lowercase, light punctuation.' },
  { id: 'casual', name: 'Casual', desc: 'Contractions, normal punctuation.' },
  { id: 'formal', name: 'Formal', desc: 'Professional wording, no contractions.' },
];

const WRITTEN: Record<AiCleanup, Record<ToneId, string>> = {
  light: {
    casual: "I was thinking we should probably leave a bit earlier because there's going to be traffic, I think.",
    formal: 'I was thinking we should probably leave a bit earlier, because there is going to be traffic, I think.',
    very_casual: "i was thinking we should probably leave a bit earlier cause there's gonna be traffic i think",
  },
  medium: {
    casual: "I think we should leave a bit earlier. There's going to be traffic.",
    formal: 'I think we should leave a little earlier, as there will be traffic.',
    very_casual: "i think we should leave a bit earlier, there's gonna be traffic",
  },
  high: {
    casual: "Let's leave earlier. There'll be traffic.",
    formal: 'We should leave earlier. There will be traffic.',
    very_casual: "let's leave earlier, there'll be traffic",
  },
};

const isAi = (cleanup: string): cleanup is AiCleanup => cleanup in WRITTEN;
const isTone = (tone: string): tone is ToneId => tone in WRITTEN.light;

/** Tone and instructions are only read by AI cleanup, not by Off or the older Basic rules. */
export const usesTone = isAi;

/** How the spoken example comes out. Basic ("rules") has no tone, so it reads like Light. */
export function writtenExample(cleanup: string, tone: string): string {
  if (cleanup === 'none') return SPOKEN_EXAMPLE;
  if (!isAi(cleanup)) return WRITTEN.light.casual;
  return WRITTEN[cleanup][isTone(tone) ? tone : 'casual'];
}

export function cleanupName(id: string): string {
  if (id === 'rules') return 'Basic (previous setting)';
  return CLEANUP_LEVELS.find((level) => level.id === id)?.name ?? id;
}

export function toneName(id: string): string {
  return TONES.find((tone) => tone.id === id)?.name ?? id;
}
