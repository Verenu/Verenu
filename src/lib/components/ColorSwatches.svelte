<script lang="ts">
  import { isHexColor } from '../contextIcon';
  import Icon from './Icon.svelte';

  type Choice = { id: string; label: string; value: string };
  let { label, choices, value, onchange, defaultLabel = null, customFallback = '#7c9ebc' }: {
    label: string;
    choices: readonly Choice[];
    value: string | null;
    onchange: (color: string | null) => void;
    defaultLabel?: string | null;
    customFallback?: string;
  } = $props();

  const norm = (color: string | null) => color?.toLowerCase() ?? null;
  const isPreset = $derived(choices.some((choice) => norm(choice.value) === norm(value)));
  const customActive = $derived(!!value && !isPreset && isHexColor(value));
</script>

<div class="swatch-row" role="group" aria-label={label}>
  {#if defaultLabel}
    <button type="button" class="swatch swatch-default" class:is-selected={!value} aria-pressed={!value} aria-label={defaultLabel} title={defaultLabel} onclick={() => onchange(null)}>
      <Icon name="close" size={11} stroke={2.2} />
    </button>
  {/if}
  {#each choices as choice (choice.id)}
    <button type="button" class="swatch" class:is-selected={norm(value) === norm(choice.value)} aria-pressed={norm(value) === norm(choice.value)} style:background={choice.value} aria-label={choice.label} title={choice.label} onclick={() => onchange(choice.value)}></button>
  {/each}
  <span class="swatch swatch-custom" class:is-selected={customActive} style:background={customActive ? value : undefined} title="Custom color">
    <input type="color" aria-label="{label}: custom color" value={value && isHexColor(value) ? value : customFallback} oninput={(event) => onchange(event.currentTarget.value)} />
    {#if !customActive}
      <Icon name="plus" size={12} stroke={2.2} />
    {/if}
  </span>
</div>

<style>
  .swatch-row { display: flex; flex-wrap: wrap; align-items: center; gap: var(--s-2); padding: 4px; }
  .swatch { position: relative; display: grid; place-items: center; flex: 0 0 auto; width: 24px; height: 24px; padding: 0; border: 1px solid color-mix(in srgb, var(--ink) 14%, transparent); border-radius: 50%; cursor: pointer; }
  .swatch:active { transform: scale(0.94); }
  .swatch.is-selected { outline: 2px solid var(--ink); outline-offset: 2px; }
  .swatch:focus-within, button.swatch:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .swatch-default, .swatch-custom { border-color: var(--line-strong); background: var(--card); color: var(--ink-mute); }
  .swatch-custom input { position: absolute; inset: 0; width: 100%; height: 100%; padding: 0; border: 0; opacity: 0; cursor: pointer; }
  .swatch-custom :global(svg) { pointer-events: none; }
  @media (pointer: coarse) { .swatch { width: 32px; height: 32px; } }
</style>
