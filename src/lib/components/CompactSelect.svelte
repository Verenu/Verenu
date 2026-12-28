<script lang="ts" generics="T extends string | number">
  import { fly } from 'svelte/transition';
  import { expoOut } from 'svelte/easing';
  import Dropdown from './Dropdown.svelte';
  import Dialog from './Dialog.svelte';
  import Icon from './Icon.svelte';
  import { haptic } from '../phone/native';
  import { phone } from '../phone/phone.svelte';
  import { fitMenu } from '../menuFit';
  import { MOTION_MS, MOTION_PX, menuPop, motionMs, motionPx } from '../motion';

  let {
    value,
    options,
    label,
    display,
    onchange,
    onopen,
    class: className = '',
    menuId,
    width,
    menuMinWidth,
    openAbove = false,
    align = 'end',
  }: {
    value: T;
    options: { value: T; label: string; description?: string }[];
    label: string;
    /** Shown on the button instead of the option's label, in lighter text, when the value is inherited. */
    display?: string;
    onchange: (value: T) => void;
    /** Called as the choices open on a phone, for a list that can change while the page is up. */
    onopen?: () => void;
    class?: string;
    menuId?: string;
    /** Fixed trigger width in px, so a changing label never moves its neighbors. */
    width?: number;
    menuMinWidth?: number;
    openAbove?: boolean;
    /** The trigger edge the menu lines up with. Use 'start' for a trigger near the left side of the page. */
    align?: 'start' | 'end';
  } = $props();

  let open = $state(false);
  /** A list this long gets a search field on a phone, under the thumb. */
  const LONG = 14;
  let query = $state('');
  const found = $derived(query.trim() ? options.filter((option) => option.label.toLowerCase().includes(query.trim().toLowerCase())) : options);
  /** A long list opens at the choice in use. */
  const atChoice = (node: HTMLElement) => { requestAnimationFrame(() => node.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'center' })); };
  let dropdown = $state<Dropdown>();
  const id = `compact-select-${Math.random().toString(36).slice(2, 9)}`;
  const current = $derived(options.find((option) => option.value === value)?.label ?? '');

  function pick(next: T) {
    open = false;
    haptic('tick');
    if (next !== value) onchange(next);
  }
</script>

{#if phone.on}
  <div class="ui-dropdown compact-select {className}">
    <button type="button" class="ui-dropdown-trigger ui-dropdown-trigger--compact" aria-label={label} aria-haspopup="dialog" onclick={() => { haptic('light'); onopen?.(); query = ''; open = true; }}>
      <span class="compact-select-label" class:inherited={display !== undefined}>{display ?? current}</span>
      <Icon name="chevronRight" size={16} />
    </button>
  </div>
  {#if open}
    {#snippet finder()}
      <label class="ph-field"><Icon name="search" size={20} /><input bind:value={query} type="text" inputmode="search" enterkeyhint="search" aria-label="Search" placeholder="Search" autocomplete="off" autocapitalize="off" spellcheck="false" /></label>
    {/snippet}
    <!-- Setup covers the window at 100, and its languages open from there. -->
    <Dialog title={label} layer={110} class={options.length > LONG ? 'sheet-tall sheet-field' : ''} footer={options.length > LONG ? finder : undefined} onclose={() => { open = false; }}>
      <div id={menuId} use:atChoice class="ph-options" role="listbox" aria-label={label}>
        {#each found as option (option.value)}
          <button type="button" class="ph-option" role="option" aria-selected={option.value === value} onclick={() => pick(option.value)}>
            <span>{option.label}{#if option.description}<small>{option.description}</small>{/if}</span><Icon name="check" size={20} />
          </button>
        {:else}<p class="ph-empty">Nothing matches "{query.trim()}".</p>{/each}
      </div>
    </Dialog>
  {/if}
{:else}
<Dropdown bind:this={dropdown} bind:open closeSelector={`.${id}`}>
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
      onkeydown={(event) => void dropdown?.type(event)}
    >
      <span class="compact-select-label" class:inherited={display !== undefined}>{#key display ?? current}<span class="compact-select-text" in:fly={{ y: motionPx(MOTION_PX.lift), duration: motionMs(MOTION_MS.base), easing: expoOut }}>{display ?? current}</span>{/key}</span>
      <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>
    </button>
    {#if open}
      <div
        id={menuId}
        use:fitMenu={openAbove}
        class="ui-dropdown-menu ui-dropdown-menu--padded compact-select-menu scroll-styled scroll-thumb-elev"
        class:align-start={align === 'start'}
        style:min-width={menuMinWidth !== undefined ? `${menuMinWidth}px` : undefined}
        role="listbox"
        tabindex="-1"
        aria-label={label}
        transition:menuPop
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
      </div>
    {/if}
  </div>
</Dropdown>
{/if}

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

  /* The new choice rolls up into place. An inline-block keeps the text's own width and ellipsis. */
  .compact-select-text { display: inline-block; max-width: 100%; overflow: hidden; text-overflow: ellipsis; vertical-align: bottom; }
  .compact-select-label.inherited { color: var(--ink-mute); }

  .compact-select-menu {
    max-width: min(320px, 100cqw);
    min-width: 100%;
    width: max-content;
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
