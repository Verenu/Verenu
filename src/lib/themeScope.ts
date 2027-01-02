import { applyAccentTheme, type TokenTarget } from './accentTheme';
import { applyOmarchyPalette, effectiveAccent, type OmarchyTheme } from './omarchyTheme';

export type ScopedLook = { theme: 'light' | 'dark'; palette: OmarchyTheme | null; accent: string | null };

type Tokens = Map<string, string>;
let stock: { light: Tokens; dark: Tokens } | null = null;

function stockTokens(): { light: Tokens; dark: Tokens } {
  if (stock) return stock;
  const root: Tokens = new Map();
  const dark: Tokens = new Map();
  for (const sheet of document.styleSheets) {
    let rules: CSSRuleList;
    try {
      rules = sheet.cssRules;
    } catch {
      continue;
    }
    for (const rule of rules) {
      if (!(rule instanceof CSSStyleRule)) continue;
      const target = rule.selectorText === ':root' ? root
        : /^:root\[data-theme=["']?dark["']?\]$/.test(rule.selectorText) ? dark : null;
      if (!target) continue;
      for (const name of rule.style) {
        if (name.startsWith('--')) target.set(name, rule.style.getPropertyValue(name).trim());
      }
    }
  }
  const light: Tokens = new Map();
  for (const name of dark.keys()) {
    const value = root.get(name);
    if (value !== undefined) light.set(name, value);
  }
  const tokens = { light, dark };
  if (dark.size) stock = tokens;
  return tokens;
}

function collect(values: Tokens): TokenTarget {
  return {
    style: {
      getPropertyValue: (name) => values.get(name) ?? '',
      setProperty: (name, value) => void (value && values.set(name, value)),
      removeProperty: (name) => {
        const previous = values.get(name) ?? '';
        values.delete(name);
        return previous;
      },
    },
  };
}

const cache = new Map<string, string>();

function lookTokens(look: ScopedLook): Tokens {
  const values = new Map(stockTokens()[look.theme]);
  if (look.palette) {
    const own: Tokens = new Map();
    applyOmarchyPalette(collect(own), look.palette);
    for (const [name, value] of own) values.set(name, value);
  }
  const accents = new Map(look.palette ? values : []);
  applyAccentTheme(collect(accents), effectiveAccent(look.accent, look.palette));
  for (const [name, value] of accents) values.set(name, value);
  return values;
}

const PICTURE_TOKENS = [
  '--paper', '--sidebar-bg', '--line',
  '--ink', '--ink-soft', '--ink-mute', '--control-active', '--accent', '--live', '--voice',
  '--pill-bg', '--pill-line', '--pill-bar',
];

function pick(values: Tokens, names: readonly string[]): Tokens {
  const picked: Tokens = new Map();
  const add = (name: string) => {
    const value = values.get(name);
    if (value === undefined || picked.has(name)) return;
    picked.set(name, value);
    for (const [, used] of value.matchAll(/var\((--[\w-]+)/g)) add(used);
  };
  names.forEach(add);
  return picked;
}

export function scopedThemeStyle(look: ScopedLook): string {
  const key = JSON.stringify(look);
  const known = cache.get(key);
  if (known !== undefined) return known;
  const values = pick(lookTokens(look), PICTURE_TOKENS);
  const style = [`color-scheme:${look.theme}`, ...Array.from(values, ([name, value]) => `${name}:${value}`)].join(';');
  if (cache.size > 300) cache.clear();
  if (stock) cache.set(key, style);
  return style;
}
