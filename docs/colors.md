# Verenu Color Palette

Verenu uses neutral gray surfaces and text with restrained accent color usage. Light mode uses near-white grays and dark mode uses charcoal grays. The accent never tints the page backgrounds.

## Neutral surfaces

| Token | Light | Dark | Usage |
|---|---:|---:|---|
| `--sidebar-bg` | `#f4f3f1` | `#0f0e0d` | Sidebar and navigation rail |
| `--paper` | `#fbfaf9` | `#151413` | Main page background |
| `--paper-2` | `#f5f4f2` | `#1d1c1b` | Quiet fills: badges, icon tiles, notes |
| `--paper-3` | `#eae8e6` | `#292726` | Tracks behind segmented controls and meters |
| `--card` | `#ffffff` | between paper and elevated | Cards, inputs, secondary buttons |
| `--bg-elev` | `#ffffff` | `#1e1d1c` | Menus, dialogs, and popovers |
| `--control-hover` / `--control-active` | `#ecebe8` / `#e3e1de` | `#232221` / `#2c2a29` | Hovered and selected rows |

The sidebar is visibly darker than the page in both themes, so the page reads as the lit surface.

## Text and lines

| Token | Light | Dark | Usage |
|---|---:|---:|---|
| `--ink` | `#141312` | `#f4f3f0` | Titles and figures |
| `--ink-strong` | `#232120` | `#fbfbf9` | Labels |
| `--ink-soft` | `#413f3d` | `#cecbc8` | Body text |
| `--ink-mute` | `#6b6966` | `#9c9995` | Descriptions. The lightest color allowed for text someone must read. |
| `--ink-faint` | `#83817d` | `#807d79` | Placeholders and decorative icons |
| `--line` | `#e6e4e2` | `#2b2928` | Card edges and dividers |
| `--line-soft` | `#efedeb` | `#222220` | Dividers inside a card |
| `--line-strong` | `#d4d2cf` | `#3c3a38` | Edges of controls |

## Accent

Ink is the default accent: black in light mode, white in dark mode. Users can replace it in **Settings -> Appearance**. Custom accents are stored as a six-digit hex color, and the app derives readable soft, ink, and foreground variants. Exact `#000000` and `#FFFFFF` picks are treated as adaptive defaults and stored as unset. While a theme is active they are stored as `#010101` and `#FEFEFE` instead, so the theme does not replace them with its own accent.

| Token | Usage |
|---|---|
| `--accent`, `--accent-ink`, `--accent-soft`, `--on-accent` | Toggles, selection |
| `--focus` | Focus outlines. The accent, moved toward the text color when it is too pale or too dark to see |
| `--accent-theme-default` | Stable Default swatch (not overridden by custom accents) |
| `--hero-accent` | Accent on an always-dark surface |

## Voice

`--voice` (`#3a62d8` light, `#8fa9ff` dark) and `--voice-soft` mark things that are live or measured: recording, progress, and the emphasized series in a chart. They are not for buttons, links, or selection. In the desktop window they are the accent, whatever it is, so a page never shows a hue nobody picked. `src/ui.css` points `--voice` at `--live`, the accent exactly as picked unless it would vanish into the page. Text in that color uses `--voice-ink`, which is adjusted until it reads clearly. The pill shows a voice in the accent as well. The Android layout follows a picked accent, but keeps the values above, or the hue of a built-in theme, while no accent is picked.

## Status

`--success`, `--warning`, and `--danger` each have a `-bg` and a `-line` pair. Always pair a status color with a word or an icon.

## Typography

- Sans: Inter, with optical sizing, so titles use its display cut
- Mono: JetBrains Mono, for keys, ids, and code only
- Serif: Fraunces, for the Verenu wordmark only

## Design principles

1. Neutral near-white and charcoal surfaces create structure without reading as cream, beige, orange, or brown.
2. Accent color is reserved for important actions and feedback.
3. Text size, weight, and muted color establish hierarchy before borders do.
4. Sidebar and content surfaces are clearly distinct in both themes.
5. Semantic tokens are the source of truth for component colors.
