<script lang="ts">
  import { onMount } from 'svelte';
  import Icon from '../../components/Icon.svelte';

  /** One menu for the whole list, placed next to the row button that opened it. */
  let { trigger, note = '', keyboard = false, oncopy, onviewlogs, ondelete, onclose }: {
    trigger: HTMLElement;
    note?: string;
    keyboard?: boolean;
    oncopy: () => void;
    onviewlogs: () => void;
    ondelete: () => void;
    onclose: () => void;
  } = $props();

  let menu = $state<HTMLElement | null>(null);
  let confirming = $state(false);
  let place = $state({ top: 0, left: 0 });
  const MARGIN = 8;

  function close(returnFocus = false) {
    if (returnFocus && trigger.isConnected) trigger.focus();
    onclose();
  }

  function choose(action: () => void) {
    if (trigger.isConnected) trigger.focus();
    // Before closing: the list forgets which row this is as soon as the menu closes.
    action();
    onclose();
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape' || event.key === 'Tab') {
      if (event.key === 'Escape') event.preventDefault();
      event.stopPropagation();
      close(true);
      return;
    }
    const items = [...(menu?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])];
    const at = items.indexOf(document.activeElement as HTMLElement);
    const next =
      event.key === 'ArrowDown' ? (at + 1) % items.length
      : event.key === 'ArrowUp' ? (at <= 0 ? items.length : at) - 1
      : event.key === 'Home' ? 0
      : event.key === 'End' ? items.length - 1
      : -1;
    if (next < 0) return;
    event.preventDefault();
    items[next].focus();
  }

  onMount(() => {
    if (!menu) return;
    const anchor = trigger.getBoundingClientRect();
    const { offsetWidth: width, offsetHeight: height } = menu;
    const below = anchor.bottom + 4;
    place = {
      left: Math.max(MARGIN, Math.min(anchor.right - width, innerWidth - width - MARGIN)),
      top: below + height + MARGIN > innerHeight ? Math.max(MARGIN, anchor.top - height - 4) : below,
    };
    (keyboard ? menu.querySelector<HTMLElement>('[role="menuitem"]') : menu)?.focus({ preventScroll: true });

    const away = (event: Event) => {
      if (event.target instanceof Node && (menu?.contains(event.target) || trigger.contains(event.target))) return;
      close();
    };
    window.addEventListener('pointerdown', away);
    window.addEventListener('scroll', away, { capture: true, passive: true });
    return () => {
      window.removeEventListener('pointerdown', away);
      window.removeEventListener('scroll', away, { capture: true });
    };
  });
</script>

<div
  bind:this={menu}
  class="ui-dropdown-menu ui-dropdown-menu--padded history-row-menu"
  role="menu"
  aria-label="Dictation actions"
  tabindex="-1"
  style:top="{place.top}px"
  style:left="{place.left}px"
  onkeydown={onKeydown}
>
  {#if note}<p class="menu-note">{note}</p>{/if}
  <button type="button" role="menuitem" class="ui-dropdown-option" onclick={() => choose(oncopy)}><Icon name="copy" size={14} />Copy</button>
  <button type="button" role="menuitem" class="ui-dropdown-option" onclick={() => choose(onviewlogs)}><Icon name="file" size={14} />View logs</button>
  <button
    type="button"
    role="menuitem"
    class="ui-dropdown-option menu-danger"
    class:confirming
    onclick={() => { if (confirming) choose(ondelete); else confirming = true; }}
  ><Icon name="trash" size={14} />{confirming ? 'Confirm delete' : 'Delete'}</button>
</div>

<style>
  .history-row-menu {
    position: fixed;
    right: auto;
    z-index: 75;
    min-width: 176px;
    max-width: 280px;
    outline: 0;
    transform-origin: top right;
    animation: menu-in var(--ui-duration-fast) var(--ui-ease-out);
  }
  @keyframes menu-in { from { opacity: 0; transform: translate3d(0, -4px, 0) scale(0.98); } }
  .menu-note { margin: 0; padding: 6px 10px 7px; color: var(--ink-mute); font-size: var(--fs-caption); line-height: 1.45; overflow-wrap: anywhere; }
  button { display: flex; align-items: center; gap: 9px; }
  .menu-danger:hover { color: var(--danger); }
  .menu-danger.confirming,
  .menu-danger.confirming:hover { background: var(--danger-bg); color: var(--danger); font-weight: 500; }
  @media (prefers-reduced-motion: reduce) {
    .history-row-menu { animation: none; }
  }
</style>
