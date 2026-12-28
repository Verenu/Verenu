import { normalizeAccentColor } from './accentTheme';
import { READABLE, VISIBLE, contrast, readableOn, worstContrast } from './colorMath';
import { customPalette, type CustomTheme } from './customTheme';
import { applyOmarchyPalette } from './omarchyTheme';

type Draft = { palette: CustomTheme; accent: string | null };
export type ReadabilityIssue = { id: string; message: string; fix: Partial<Draft> };

function listWords(words: string[]): string {
  return words.length < 2 ? words.join('') : `${words.slice(0, -1).join(', ')} and ${words[words.length - 1]}`;
}

/** The colors a palette ends up with, including the ones left on Auto. */
export function resolvedColors(palette: CustomTheme): { background: string; sidebar: string; surface: string; ink: string } {
  const values = new Map<string, string>();
  applyOmarchyPalette({
    style: {
      getPropertyValue: (name) => values.get(name) ?? '',
      setProperty: (name, value) => void (value && values.set(name, value)),
      removeProperty: () => '',
    },
  }, customPalette(palette));
  const color = (name: string) => values.get(name) ?? '#000000';
  return { background: color('--paper'), sidebar: color('--sidebar-bg'), surface: color('--bg-elev'), ink: color('--ink') };
}

/** What would be hard to read or see in a theme, in plain words, each with a change that solves it. */
export function readabilityIssues({ palette, accent }: Draft): ReadabilityIssue[] {
  const text = normalizeAccentColor(palette.foreground);
  if (!text || !normalizeAccentColor(palette.background)) return [];
  const { background, sidebar, surface, ink } = resolvedColors(palette);
  const issues: ReadabilityIssue[] = [];

  // One text color is used everywhere, so a surface far from the page can rule out every choice.
  const best = Math.max(worstContrast('#000000', [background, sidebar, surface]), worstContrast('#ffffff', [background, sidebar, surface]));
  if (best < READABLE) {
    const field = contrast(background, sidebar) >= contrast(background, surface) ? 'sidebar' : 'surface';
    issues.push({
      id: 'surfaces',
      message: `No text color works on both the background and the ${field === 'sidebar' ? 'sidebar' : 'cards'}.`,
      fix: { palette: { ...palette, [field]: null } },
    });
  } else {
    const places = [['background', background], ['sidebar', sidebar], ['cards', surface]] as const;
    const weak = places.filter(([, color]) => contrast(text, color) < READABLE).map(([name]) => name);
    if (weak.length) {
      issues.push({
        id: 'text',
        message: `Text is hard to read on the ${listWords(weak)}. Verenu shows a stronger shade.`,
        fix: { palette: { ...palette, foreground: ink.toUpperCase() } },
      });
    }
  }

  const chosen = normalizeAccentColor(accent);
  if (chosen && contrast(chosen, background) < VISIBLE) {
    const edge = contrast('#ffffff', background) > contrast('#000000', background) ? '#ffffff' : '#000000';
    issues.push({
      id: 'accent',
      message: 'The accent is hard to see on the background.',
      fix: { accent: readableOn(chosen, [background], VISIBLE, edge).toUpperCase() },
    });
  }
  return issues;
}
