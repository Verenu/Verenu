import { readableOn, relativeLuminance } from '../colorMath';

/** What shapes need against their background. Text would need 4.5. */
const VISIBLE = 3;

/**
 * The accent as the pill's bars wear it: the chosen color, moved only as far as it takes to see it on the pill.
 * `body` is the pill's background as the stylesheet has it, which a build may shorten to `#fff`.
 */
export function voiceTone(accent: string, body: string): string {
  const paper = body.trim().replace(/^#([0-9a-f])([0-9a-f])([0-9a-f])$/i, '#$1$1$2$2$3$3');
  if (!/^#[0-9a-f]{6}$/i.test(paper)) return accent;
  return readableOn(accent, [paper], VISIBLE, relativeLuminance(paper) <= 0.4 ? '#FFFFFF' : '#000000');
}
