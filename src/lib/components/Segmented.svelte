<script lang="ts" generics="T extends string | number">
  import { icons } from '../icons';
  import Icon from './Icon.svelte';

  let {
    value,
    options,
    label,
    onchange,
    optionClass = '',
    disabled = false,
  }: {
    value: T;
    options: { value: T; label: string; icon?: keyof typeof icons }[];
    label: string;
    onchange: (value: T) => void;
    /** Extra class on each option, for a selector a test relies on. */
    optionClass?: string;
    disabled?: boolean;
  } = $props();

  const index = $derived(options.findIndex((option) => option.value === value));
  let root = $state<HTMLDivElement | null>(null);

  function pick(next: number, focus = false) {
    const option = options[next];
    if (!option || disabled) return;
    if (focus) root?.querySelectorAll<HTMLElement>('[role="radio"]')[next]?.focus();
    if (option.value !== value) onchange(option.value);
  }

  function onkeydown(event: KeyboardEvent) {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    pick((Math.max(index, 0) + step + options.length) % options.length, true);
  }
</script>

<!-- Equal columns let the thumb move with a transform alone. -->
<div bind:this={root} class="segmented" role="radiogroup" aria-label={label} tabindex="-1" style:--count={options.length} style:--index={index} {onkeydown}>
  {#if index >= 0}<span class="segmented-thumb" aria-hidden="true"></span>{/if}
  {#each options as option, i (option.value)}
    <button
      type="button"
      class="segmented-option {optionClass}"
      class:active={i === index}
      role="radio"
      aria-checked={i === index}
      tabindex={i === index || (index < 0 && i === 0) ? 0 : -1}
      {disabled}
      onclick={() => pick(i)}
    >{#if option.icon}<Icon name={option.icon} size={14} />{/if}<span>{option.label}</span></button>
  {/each}
</div>

<style>
  .segmented { position: relative; display: inline-grid; grid-template-columns: repeat(var(--count), minmax(0, 1fr)); padding: 2px; border-radius: var(--r-sm); background: var(--paper-3); }
  .segmented:focus { outline: none; }
  .segmented-thumb { position: absolute; top: 2px; bottom: 2px; left: 2px; width: calc((100% - 4px) / var(--count)); border-radius: 6px; background: var(--bg-elev); box-shadow: 0 1px 2px rgba(0, 0, 0, 0.12); transform: translateX(calc(var(--index) * 100%)); transition: transform var(--ui-duration-base) var(--ui-ease-out); }
  :global(:root[data-theme='dark']) .segmented-thumb { background: var(--line-strong); }
  .segmented-option { position: relative; display: inline-flex; align-items: center; justify-content: center; gap: 6px; min-height: 26px; padding: 3px 12px; border: 0; border-radius: 6px; background: transparent; color: var(--ink-soft); font-size: 12.5px; font-weight: 500; line-height: 1.3; white-space: nowrap; transition: color var(--ui-duration-fast) var(--ui-ease-out); }
  .segmented-option:hover, .segmented-option.active { color: var(--ink-strong); }
  .segmented-option:focus-visible { outline: 2px solid var(--accent); outline-offset: 0; }
  .segmented-option:disabled { cursor: default; opacity: var(--ui-disabled-opacity); }
  :global(.app[data-android='true']) .segmented-option { min-height: 40px; font-size: 14px; }
</style>
