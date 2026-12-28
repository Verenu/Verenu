<script lang="ts">
  import { isLinux, isMac, isWindows } from '../../platform';
  import { hotkeyCodes, hotkeyLabels } from '../../hotkey.svelte';
  import { desktopShortcut } from '../../shortcutStatus.svelte';

  /**
   * The edge of the person's own keyboard, so they find the shortcut by place and not by name.
   * The other keys are only there for that, so they stay faint.
   * A mouse cannot hold two keys, so holding the drawing holds the whole shortcut.
   */
  let { held, down = false, disabled = false, nudge = 0, onpress, onrelease }: {
    held: ReadonlySet<string>;
    /** The whole shortcut is held, however that happened. */
    down?: boolean;
    disabled?: boolean;
    /** Goes up after a tap that was too short. The keys then show a proper hold. */
    nudge?: number;
    onpress: () => void;
    onrelease: () => void;
  } = $props();

  type Key = { label: string; glyph?: string; logo?: boolean; code?: string; grow?: number };
  const SPACE: Key = { label: 'space', code: 'Space', grow: 4.2 };
  const row: Key[] = isMac
    ? [{ label: 'fn', code: 'Fn' }, { label: 'control', glyph: '⌃', code: 'Control' }, { label: 'option', glyph: '⌥', code: 'Alt' }, { label: 'command', glyph: '⌘', code: 'Meta' }, SPACE]
    : [{ label: 'Ctrl', code: 'Control' }, { label: isLinux ? 'Super' : 'Windows', logo: isWindows, code: 'Meta' }, { label: 'Alt', code: 'Alt' }, { ...SPACE, label: 'Space' }];
  const plain = (code: string) => code.replace(/^(Control|Meta|Alt)(Left|Right)$/, '$1');

  /** The desktop has not turned the shortcut on, so there is no key to show and this is a plain button. */
  const TALK: Key = { label: 'Hold to talk', code: 'talk' };
  const noShortcut = $derived(desktopShortcut('dictation')?.active === null);
  const wanted = $derived(noShortcut ? ['talk'] : hotkeyCodes().filter(Boolean).map(plain));
  /** The bottom row when the shortcut lives there, or else only the shortcut's own keys. */
  const keys = $derived(noShortcut ? [TALK] : wanted.every((code) => row.some((key) => key.code === code))
    ? row
    : hotkeyLabels().map((label, i): Key => ({ label, code: wanted[i] })));
  const lit = $derived(new Set([...held].map(plain)));

  function press(event: PointerEvent) {
    if (event.button !== 0) return;
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    onpress();
  }
  function keydown(event: KeyboardEvent) {
    if (event.key !== 'Enter' || event.repeat) return;
    event.preventDefault();
    onpress();
  }
</script>

{#key nudge}
  <button
    type="button" class="keys" class:show={nudge > 0} class:row={keys === row} {disabled}
    aria-label="Hold to talk" data-testid="hold-to-talk"
    onpointerdown={press} onpointerup={onrelease} onpointercancel={onrelease}
    onkeydown={keydown} onkeyup={(event) => { if (event.key === 'Enter') onrelease(); }}
    oncontextmenu={(event) => event.preventDefault()}
  >
    {#each keys as key, i (key.code ?? key.label)}
      {@const mine = wanted.includes(key.code ?? '')}
      <span class="key" class:mine class:down={mine && (down || lit.has(key.code ?? ''))} style:--i={i} style:flex-grow={key.grow ?? (mine ? 1.35 : 1)}>
        <span class="side"></span>
        <span class="cap">
          {#if key.logo}<svg width="16" height="16" viewBox="0 0 18 18" fill="currentColor" aria-hidden="true"><path d="M1 1h7.4v7.4H1zM9.6 1H17v7.4H9.6zM1 9.6h7.4V17H1zM9.6 9.6H17V17H9.6z"/></svg>{/if}
          {#if key.glyph}<span class="glyph">{key.glyph}</span>{/if}
          {key.label}
        </span>
      </span>
    {/each}
  </button>
{/key}

<style>
  .keys {
    --travel: 5px;
    display: flex; gap: 8px; width: 100%; height: 100%; padding: 0 0 var(--travel); box-sizing: border-box;
    border: 0; background: none; border-radius: var(--r-md); cursor: pointer; touch-action: none;
    user-select: none; -webkit-user-select: none; font-family: var(--sans);
  }
  .keys:not(.row) { justify-content: center; }
  .keys:not(.row) .key { flex: 0 0 auto; min-width: 88px; }
  .keys:not(.row) .key:only-child { min-width: min(280px, 100%); }
  .keys:focus-visible { outline: 2px solid var(--focus); outline-offset: 6px; }
  .keys:disabled { cursor: default; }
  .key { position: relative; display: block; flex: 1 1 0; min-width: 0; height: 100%; }
  /* The row is laid down key by key. */
  .keys:not(.show) .key { animation: lay 480ms var(--ui-ease-out) calc(160ms + var(--i) * 45ms) backwards; }
  @keyframes lay { from { opacity: 0; transform: translate3d(0, 18px, 0); } }
  .side, .cap { position: absolute; inset: 0; border-radius: var(--r-md); }
  .cap {
    display: flex; align-items: center; justify-content: center; gap: 8px; padding: 0 12px; box-sizing: border-box;
    border: 1px dashed var(--line); color: var(--ink-faint); font-size: 13px; font-weight: 500; white-space: nowrap;
    transition: transform 260ms var(--ui-ease-spring), background-color 200ms ease, border-color 200ms ease, color 200ms ease;
  }
  /* The cap travels over a wall that stays put, so pressing it looks like a real key. */
  .mine .side { background: var(--ink); transform: translateY(var(--travel)); }
  .mine .cap { background: var(--card); border: 1px solid var(--ink); color: var(--ink); font-size: 15.5px; }
  .mine.down .cap { transform: translateY(var(--travel)); background: var(--voice); border-color: var(--voice); color: var(--on-accent); transition: transform 60ms ease-out, background-color 60ms ease-out, border-color 60ms ease-out; }
  .glyph { font-size: 18px; }
  .show .mine:not(.down) .cap { animation: hold 1.9s var(--ui-ease-out) 200ms; }
  @keyframes hold { 0%, 100% { transform: none; } 12%, 82% { transform: translateY(var(--travel)); } }
  @media (prefers-reduced-motion: reduce) {
    .cap { transition: none; }
    .keys:not(.show) .key { animation: none; }
    .show .mine:not(.down) .cap { animation: none; }
  }
</style>
