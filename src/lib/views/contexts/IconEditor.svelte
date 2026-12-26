<script lang="ts">
  import { untrack } from 'svelte';
  import { CONTEXT_ICON_CHOICES } from '../../icons';
  import { encodeContextIcon, iconKindFor, iconText, parseContextIcon } from '../../contextIcon';
  import ColorSwatches from '../../components/ColorSwatches.svelte';
  import ContextIcon from '../../components/ContextIcon.svelte';
  import Icon from '../../components/Icon.svelte';
  import Segmented from '../../components/Segmented.svelte';

  let { icon = $bindable(), color = $bindable() }: { icon: string | null; color: string | null } = $props();

  // Swatches are saved data, picked by people for their groups, so they stay the same in every theme.
  const COLORS = [
    { id: 'orange', label: 'Accent', value: 'var(--accent)' },
    { id: 'sage', label: 'Sage', value: 'oklch(0.65 0.09 150)' },
    { id: 'blue', label: 'Blue', value: 'oklch(0.65 0.09 250)' },
    { id: 'mauve', label: 'Mauve', value: 'oklch(0.63 0.09 350)' },
    { id: 'gold', label: 'Gold', value: 'oklch(0.72 0.11 90)' },
    { id: 'rose', label: 'Rose', value: 'oklch(0.65 0.12 15)' },
    { id: 'teal', label: 'Teal', value: 'oklch(0.66 0.08 195)' },
    { id: 'violet', label: 'Violet', value: 'oklch(0.62 0.11 295)' },
  ];
  const BADGES = [
    { id: 'teal', label: 'Teal', value: '#164e63' },
    { id: 'indigo', label: 'Indigo', value: '#3730a3' },
    { id: 'plum', label: 'Plum', value: '#6b21a8' },
    { id: 'rose', label: 'Rose', value: '#9f1239' },
    { id: 'amber', label: 'Amber', value: '#92400e' },
    { id: 'forest', label: 'Forest', value: '#166534' },
    { id: 'slate', label: 'Slate', value: '#334155' },
  ];
  const TEXTS = [
    { id: 'white', label: 'White', value: '#ffffff' },
    { id: 'sky', label: 'Sky', value: '#7dd3fc' },
    { id: 'mint', label: 'Mint', value: '#86efac' },
    { id: 'sand', label: 'Sand', value: '#fde68a' },
    { id: 'blush', label: 'Blush', value: '#fda4af' },
    { id: 'ink', label: 'Ink', value: '#111827' },
  ];

  const saved = untrack(() => parseContextIcon(icon));
  let kind = $state<'symbol' | 'custom'>(saved ? 'custom' : 'symbol');
  let text = $state(saved?.text ?? '');
  let background = $state(saved?.background ?? '#164e63');
  let foreground = $state(saved?.foreground ?? '#ffffff');

  function apply() { icon = encodeContextIcon({ text, background, foreground }); }
  function pickKind(next: 'symbol' | 'custom') {
    kind = next;
    if (next === 'symbol') icon = null;
    else apply();
  }
</script>

<div class="icon-editor">
  <div class="icon-head">
    <span class="icon-preview" style:color={color ?? undefined}><ContextIcon {icon} size={20} /></span>
    <Segmented value={kind} options={[{ value: 'symbol', label: 'Symbol' }, { value: 'custom', label: 'Letters or emoji' }]} label="Icon type" onchange={pickKind} />
  </div>
  {#if kind === 'symbol'}
    <div class="icon-grid" role="radiogroup" aria-label="Context group icon">
      {#each CONTEXT_ICON_CHOICES as name (name)}
        <button type="button" class="icon-choice" class:is-selected={icon === name} style:color={icon === name && color ? color : undefined} role="radio" aria-checked={icon === name} aria-label={name} onclick={() => { icon = icon === name ? null : name; }}><Icon {name} size={16} /></button>
      {/each}
    </div>
    <ColorSwatches label="Icon color" choices={COLORS} value={color} defaultLabel="Default color" onchange={(next) => { color = next; }} />
  {:else}
    <input id="context-icon-text" class="ui-input" value={text} aria-label="Letters or emoji, up to two" placeholder="Up to two letters or emoji" autocomplete="off" oninput={(event) => { text = iconText(event.currentTarget.value); apply(); event.currentTarget.value = text; }} />
    {#if iconKindFor(text) === 'letters'}
      <div class="swatch-line"><span>Background</span><ColorSwatches label="Badge color" choices={BADGES} value={background} customFallback={background} onchange={(next) => { if (next) { background = next; apply(); } }} /></div>
      <div class="swatch-line"><span>Letters</span><ColorSwatches label="Text color" choices={TEXTS} value={foreground} customFallback={foreground} onchange={(next) => { if (next) { foreground = next; apply(); } }} /></div>
    {/if}
  {/if}
</div>

<style>
  .icon-editor { display: flex; flex-direction: column; gap: var(--s-3); }
  .icon-head { display: flex; align-items: center; gap: var(--s-3); }
  .icon-preview { display: grid; place-items: center; width: 40px; height: 40px; border: 1px solid var(--line); border-radius: var(--r-sm); background: var(--paper-2); color: var(--ink-strong); }
  .icon-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(36px, 1fr)); gap: 4px; }
  .icon-choice { display: grid; place-items: center; height: 36px; padding: 0; border: 1px solid transparent; border-radius: var(--r-sm); background: transparent; color: var(--ink-mute); cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out), color var(--ui-duration-fast) var(--ui-ease-out); }
  .icon-choice:hover { background: var(--control-hover); color: var(--ink-strong); }
  .icon-choice.is-selected { border-color: var(--ink); background: var(--paper-2); color: var(--ink-strong); }
  .icon-choice:focus-visible { outline: 2px solid var(--accent); outline-offset: 1px; }
  .swatch-line { display: grid; grid-template-columns: 84px minmax(0, 1fr); align-items: center; color: var(--ink-soft); font-size: var(--fs-small); }
</style>
