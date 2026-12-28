<script lang="ts" generics="T extends string | number">
  import { fly } from 'svelte/transition';
  import { expoOut } from 'svelte/easing';
  import Dropdown from './Dropdown.svelte';
  import Dialog from './Dialog.svelte';
  import Icon from './Icon.svelte';
  import { haptic } from '../phone/native';
  import { phone } from '../phone/phone.svelte';
  import { MOTION_MS, motionMs } from '../motion';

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
    second,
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
    /** A second choice in the same menu, under its own heading. The button keeps showing the first. */
    second?: { label: string; value: number; options: { value: number; label: string }[]; onchange: (value: number) => void };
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

  /** Opens toward the side with room, and never past the edge of the area that scrolls or holds it. */
  function fit(menu: HTMLElement) {
    const trigger = menu.parentElement!.getBoundingClientRect();
    let [top, bottom] = [0, innerHeight];
    for (let el = menu.parentElement!.parentElement; el; el = el.parentElement) {
      if (getComputedStyle(el).overflowY === 'visible') continue;
      const box = el.getBoundingClientRect();
      [top, bottom] = [Math.max(top, box.top), Math.min(bottom, box.bottom)];
    }
    const room = { above: trigger.top - top - 12, below: bottom - trigger.bottom - 12 };
    const wanted = Math.min(menu.scrollHeight + 2, parseFloat(getComputedStyle(menu).maxHeight) || Infinity);
    const above = openAbove ? room.above >= wanted || room.above >= room.below : room.below < wanted && room.above > room.below;
    menu.classList.toggle('open-above', above);
    menu.style.maxHeight = `${Math.max(120, Math.min(wanted, above ? room.above : room.below))}px`;
  }

  function pickSecond(next: number) {
    open = false;
    haptic('tick');
    if (second && next !== second.value) second.onchange(next);
  }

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
      {#if second}
        <h3 class="ph-options-head">{second.label}</h3>
        <div class="ph-options" role="listbox" aria-label={second.label}>
          {#each second.options as option (option.value)}
            <button type="button" class="ph-option" role="option" aria-selected={option.value === second.value} onclick={() => pickSecond(option.value)}><span>{option.label}</span><Icon name="check" size={20} /></button>
          {/each}
        </div>
      {/if}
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
      <span class="compact-select-label" class:inherited={display !== undefined}>{display ?? current}</span>
      <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>
    </button>
    {#if open}
      <div
        id={menuId}
        use:fit
        class="ui-dropdown-menu ui-dropdown-menu--padded compact-select-menu scroll-styled scroll-thumb-elev"
        class:two-lists={second !== undefined}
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

  .compact-select-label.inherited { color: var(--ink-mute); }

  .compact-select-menu {
    max-width: min(320px, 100cqw);
    min-width: 100%;
    width: max-content;
  }

  .compact-select-menu.two-lists { --ui-dropdown-menu-max-height: min(440px, 60vh); }
  .second { display: grid; gap: inherit; margin-top: 4px; padding-top: 4px; border-top: 1px solid var(--line-soft); }
  .second-head { padding: 6px 10px 2px; color: var(--ink-mute); font-size: var(--fs-caption); }

  .compact-select-menu:global(.open-above) {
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
