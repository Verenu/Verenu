<script lang="ts">
  import { overlayOpen } from '../../overlays';

  let { id, open, name, disabled = false, onclick }: { id: string; open: boolean; name: string; disabled?: boolean; onclick: () => void } = $props();
  let button = $state<HTMLButtonElement | null>(null);

  function onkeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || event.defaultPrevented || !open || !button?.offsetParent || overlayOpen()) return;
    const at = event.target instanceof Element ? event.target : null;
    const row = at?.closest('.integration');
    if (!row?.contains(button) && (at?.closest('input:not(.settings-search input:placeholder-shown), textarea, select') || row?.querySelector('.setup-toggle.open'))) return;
    event.preventDefault();
    if (!disabled) onclick();
  }
</script>

<svelte:document {onkeydown} />

<button bind:this={button} {id} type="button" class="btn-ghost btn-compact setup-toggle" class:open {disabled} aria-label={open ? 'Cancel' : `Set up ${name}`} aria-expanded={open} {onclick}>
  <span aria-hidden={open}>Set up</span><span aria-hidden={!open}>Cancel</span>
</button>

<style>
  .setup-toggle { display: inline-grid; justify-items: center; overflow: hidden; }
  span { grid-area: 1 / 1; transition: opacity var(--ui-duration-fast) var(--ui-ease-out), transform var(--ui-duration-base) var(--ui-ease-out); }
  .setup-toggle:not(.open) span:last-child { opacity: 0; transform: translate3d(0, 100%, 0); }
  .setup-toggle.open span:first-child { opacity: 0; transform: translate3d(0, -100%, 0); }
  @media (prefers-reduced-motion: reduce) { span { transition: none; transform: none !important; } }
</style>
