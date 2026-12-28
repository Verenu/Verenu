<script lang="ts">
  import { foregroundForAccent, normalizeAccentColor } from '../../accentTheme';
  import { radioKeydown } from '../../radioKeys';
  import Icon from '../Icon.svelte';
  import Row from '../Row.svelte';

  let {
    value,
    fallback,
    disabled = false,
    onchange,
  }: {
    value: string | null;
    /** The accent the current colors use when none is chosen. */
    fallback: string;
    disabled?: boolean;
    onchange: (value: string | null) => void;
  } = $props();

  const presets = [
    { label: 'Blue', value: '#4F7FD8' },
    { label: 'Teal', value: '#398E94' },
    { label: 'Green', value: '#4F9C78' },
    { label: 'Amber', value: '#C9912E' },
    { label: 'Orange', value: '#D9733B' },
    { label: 'Rose', value: '#D2637A' },
    { label: 'Violet', value: '#8B6FD6' },
    { label: 'Slate', value: '#64748B' },
  ];
  const choices = $derived([{ label: 'Default', value: null as string | null }, ...presets]);
  const selected = $derived(choices.findIndex((choice) => choice.value === value));
  const custom = $derived(selected < 0 ? value : null);

  let customOpen = $state(false);
  let customButton = $state<HTMLButtonElement | null>(null);
  /** What is being typed, which may not be a color yet. Null shows the accent in use. */
  let draft = $state<string | null>(null);
  let invalid = $state(false);
  const current = $derived(value ?? fallback);

  function toggleCustom() {
    if (disabled) return;
    customOpen = !customOpen;
    draft = null;
    invalid = false;
  }

  /** Settings leaves Escape alone while this is open, so it closes this first. */
  function closeOnEscape(event: KeyboardEvent) {
    if (event.key !== 'Escape' || !customOpen) return;
    event.preventDefault();
    toggleCustom();
    customButton?.focus();
  }

  function handleHex(event: Event) {
    draft = (event.currentTarget as HTMLInputElement).value.replace(/^#+/, '').slice(0, 6).toUpperCase();
    invalid = false;
    const color = normalizeAccentColor(`#${draft}`);
    if (color && color !== value) onchange(color);
  }

  function handleBlur() {
    invalid = draft !== null && !normalizeAccentColor(`#${draft}`);
    if (!invalid) draft = null;
  }

  function pick(event: Event) {
    draft = null;
    invalid = false;
    onchange((event.currentTarget as HTMLInputElement).value.toUpperCase());
  }

  function choose(next: string | null) {
    if (disabled) return;
    customOpen = false;
    onchange(next);
  }
</script>

{#snippet customPanel()}
  <div class="custom-panel" role="presentation" onkeydown={closeOnEscape}>
    <label class="well" style:background={current}>
      <input
        type="color"
        value={current.toLowerCase()}
        aria-label="Pick an accent color"
        oninput={pick}
      />
    </label>
    <div class="hex" class:invalid>
      <span aria-hidden="true">#</span>
      <input
        value={draft ?? current.slice(1).toUpperCase()}
        aria-label="Accent color hex value"
        aria-invalid={invalid}
        maxlength="7"
        spellcheck="false"
        autocomplete="off"
        oninput={handleHex}
        onblur={handleBlur}
      />
    </div>
    {#if invalid}<span class="hint" role="alert">Use six digits, like #4F7FD8.</span>{/if}
  </div>
{/snippet}

<Row label="Accent color" target="appearance-accent-card" class="look-row" below={customOpen ? customPanel : undefined}>
  <div class="all">
    <div class="swatches" role="radiogroup" aria-label="Accent color" data-setting-target="appearance-accent">
      {#each choices as choice, index (choice.label)}
        {@const color = choice.value ?? fallback}
        <button
          type="button"
          class="swatch"
          class:selected={index === selected}
          role="radio"
          aria-checked={index === selected}
          aria-disabled={disabled}
          aria-label={choice.label}
          title={choice.label}
          tabindex={index === selected || (selected < 0 && index === 0) ? 0 : -1}
          style:--swatch={color}
          style:--tick={foregroundForAccent(color)}
          onclick={() => choose(choice.value)}
          onkeydown={(event) => radioKeydown(event, choices, index, (next) => choose(next.value))}
        ><Icon name="check" size={12} stroke={3} /></button>
      {/each}
    </div>
    <button
      type="button"
      class="swatch custom"
      class:selected={custom !== null}
      aria-expanded={customOpen}
      aria-disabled={disabled}
      aria-label={custom ? `Custom accent color, ${custom}` : 'Custom accent color'}
      title="Custom color"
      style:--swatch={custom}
      style:--tick={custom ? foregroundForAccent(custom) : undefined}
      bind:this={customButton}
      onclick={toggleCustom}
      onkeydown={closeOnEscape}
    ><Icon name={custom ? 'check' : 'plus'} size={12} stroke={custom ? 3 : 2.2} /></button>
  </div>
</Row>

<style>
  .all { display: flex; flex-wrap: wrap; gap: 8px; }
  /* One line of dots for the eye, but the custom color is a button and not one of the radio choices. */
  .swatches { display: contents; }
  .swatch {
    align-items: center;
    background: var(--swatch);
    border: 0;
    border-radius: 50%;
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--ink) 16%, transparent);
    color: var(--tick);
    cursor: pointer;
    display: inline-flex;
    flex: none;
    height: 24px;
    justify-content: center;
    padding: 0;
    position: relative;
    transition: transform var(--ui-duration-fast) var(--ui-ease-out);
    width: 24px;
  }
  .swatch :global(svg) { opacity: 0; transform: scale(0.6); transition: opacity var(--ui-duration-fast) var(--ui-ease-out), transform var(--ui-duration-base) var(--ui-ease-spring); }
  .swatch.selected :global(svg), .custom :global(svg) { opacity: 1; transform: none; }
  .swatch:hover:not([aria-disabled='true']) { transform: scale(1.1); }
  .swatch:active:not([aria-disabled='true']) { transform: scale(0.94); }
  .swatch:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .swatch[aria-disabled='true'] { cursor: default; }
  .custom:not(.selected) { background: transparent; box-shadow: none; color: var(--ink-mute); outline: 1px dashed var(--line-strong); outline-offset: -1px; }
  .custom:not(.selected):focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }

  .custom-panel { align-items: center; display: flex; flex-wrap: wrap; gap: 8px; justify-content: flex-end; padding: 8px 0 3px; }
  .well { border-radius: var(--r-sm); box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--ink) 16%, transparent); cursor: pointer; flex: none; height: 30px; overflow: hidden; position: relative; width: 44px; }
  .well:focus-within { outline: 2px solid var(--focus); outline-offset: 2px; }
  .well input { cursor: pointer; height: 100%; inset: 0; opacity: 0; position: absolute; width: 100%; }
  .hex { align-items: center; background: var(--paper); border: 1px solid var(--line-strong); border-radius: var(--r-sm); color: var(--ink-mute); display: flex; font: 12.5px var(--mono); height: 30px; padding: 0 10px; }
  .hex:focus-within { border-color: var(--focus); box-shadow: var(--ui-focus-ring); }
  .hex.invalid { border-color: var(--danger); }
  .hex input { background: transparent; border: 0; color: var(--ink); font: inherit; outline: 0; padding: 0 0 0 2px; width: 7ch; }
  .hint { color: var(--danger); font-size: var(--fs-small); order: -1; }

  :global(.app[data-android='true']) .swatch { height: 32px; width: 32px; }
  @media (prefers-reduced-motion: reduce) {
    .swatch, .swatch :global(svg) { transition: none; }
  }
</style>
