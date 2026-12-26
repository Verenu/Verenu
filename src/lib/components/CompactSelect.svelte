<script lang="ts" generics="T extends string | number">
  import { fly } from 'svelte/transition';
  import { expoOut } from 'svelte/easing';
  import Dropdown from './Dropdown.svelte';
  import { MOTION_MS, motionMs } from '../motion';

  let {
    value,
    options,
    label,
    display,
    onchange,
    class: className = '',
    menuId,
    width,
    menuMinWidth,
    openAbove = false,
    align = 'end',
    second,
  }: {
    value: T;
    options: { value: T; label: string; description?: string }[];
    label: string;
    /** Shown on the button instead of the option's label, in lighter text, when the value is inherited. */
    display?: string;
    onchange: (value: T) => void;
    class?: string;
    menuId?: string;
    /** Fixed trigger width in px, so a changing label never moves its neighbors. */
    width?: number;
    menuMinWidth?: number;
    openAbove?: boolean;
    /** The trigger edge the menu lines up with. Use 'start' for a trigger near the left side of the page. */
    align?: 'start' | 'end';
    /** A second choice in the same menu, under its own heading. The button keeps showing the first. */
    second?: { label: string; value: number; options: { value: number; label: string }[]; onchange: (value: number) => void };
  } = $props();

  let open = $state(false);
  const id = `compact-select-${Math.random().toString(36).slice(2, 9)}`;
  const current = $derived(options.find((option) => option.value === value)?.label ?? '');

  function pickSecond(next: number) {
    open = false;
    if (second && next !== second.value) second.onchange(next);
  }

  function pick(next: T) {
    open = false;
    if (next !== value) onchange(next);
  }
</script>

<Dropdown bind:open closeSelector={`.${id}`}>
  <div class="ui-dropdown compact-select {id} {className}" class:fixed={width !== undefined}>
    <button
      type="button"
      class="ui-dropdown-trigger ui-dropdown-trigger--compact"
      style:width={width !== undefined ? `${width}px` : undefined}
      aria-label={label}
      aria-expanded={open}
      aria-haspopup="listbox"
      aria-controls={menuId}
      onclick={() => (open = !open)}
    >
      <span class="compact-select-label" class:inherited={display !== undefined}>{display ?? current}</span>
      <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>
    </button>
    {#if open}
      <div
        id={menuId}
        class="ui-dropdown-menu ui-dropdown-menu--padded compact-select-menu scroll-styled scroll-thumb-elev"
        class:two-lists={second !== undefined}
        class:open-above={openAbove}
        class:align-start={align === 'start'}
        style:min-width={menuMinWidth !== undefined ? `${menuMinWidth}px` : undefined}
        role="listbox"
        tabindex="-1"
        aria-label={label}
        in:fly={{ y: 5, duration: motionMs(MOTION_MS.fast), easing: expoOut }}
        out:fly={{ y: 3, duration: motionMs(110), easing: expoOut }}
      >
        {#each options as option (option.value)}
          <button
            type="button"
            class="ui-dropdown-option"
            class:active={option.value === value}
            role="option"
            aria-selected={option.value === value}
            onclick={() => pick(option.value)}
          >
            {option.label}
            {#if option.description}<span class="ui-dropdown-option-desc">{option.description}</span>{/if}
          </button>
        {/each}
        {#if second}
          <div class="second" role="group" aria-label={second.label}>
            <div class="second-head" aria-hidden="true">{second.label}</div>
            {#each second.options as option (option.value)}
              <button type="button" class="ui-dropdown-option" class:active={option.value === second.value} role="option" aria-selected={option.value === second.value} onclick={() => pickSecond(option.value)}>{option.label}</button>
            {/each}
          </div>
        {/if}
      </div>
    {/if}
  </div>
</Dropdown>

<style>
  .compact-select {
    --ui-dropdown-trigger-height: 28px;
  }

  .compact-select .ui-dropdown-trigger {
    gap: 6px;
    white-space: nowrap;
  }

  .compact-select.fixed .ui-dropdown-trigger {
    justify-content: space-between;
  }

  .compact-select-label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .compact-select-label.inherited { color: var(--ink-mute); }

  .compact-select-menu {
    max-width: min(320px, 100cqw);
    min-width: 100%;
    width: max-content;
  }

  .compact-select-menu.two-lists { --ui-dropdown-menu-max-height: min(440px, 60vh); }
  .second { display: grid; gap: inherit; margin-top: 4px; padding-top: 4px; border-top: 1px solid var(--line-soft); }
  .second-head { padding: 6px 10px 2px; color: var(--ink-mute); font-size: var(--fs-caption); }

  .compact-select-menu.open-above {
    top: auto;
    bottom: calc(100% + 4px);
  }

  .compact-select-menu.align-start {
    right: auto;
    left: 0;
  }

  .compact-select-menu :global(.ui-dropdown-option) {
    white-space: normal;
  }

  @container settings-panel (max-width: 440px) {
    .compact-select .ui-dropdown-trigger {
      min-height: 44px;
    }

    .compact-select-menu :global(.ui-dropdown-option) {
      min-height: 44px;
      padding-block: 10px;
    }
  }
</style>
