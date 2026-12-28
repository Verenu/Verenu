<script lang="ts">
  /** Opens the setup form and turns into the way out of it, in the same place. */
  let { id, open, name, disabled = false, onclick }: { id: string; open: boolean; name: string; disabled?: boolean; onclick: () => void } = $props();
</script>

<button {id} type="button" class="btn-ghost btn-compact setup-toggle" class:open {disabled} aria-label={open ? 'Cancel' : `Set up ${name}`} aria-expanded={open} {onclick} onkeydown={(event) => { if (event.key === 'Escape' && open) { event.preventDefault(); onclick(); } }}>
  <span aria-hidden={open}>Set up</span><span aria-hidden={!open}>Cancel</span>
</button>

<style>
  /* Both words share one spot, so the button keeps its size. */
  .setup-toggle { display: inline-grid; justify-items: center; overflow: hidden; }
  span { grid-area: 1 / 1; transition: opacity var(--ui-duration-fast) var(--ui-ease-out), transform var(--ui-duration-base) var(--ui-ease-out); }
  .setup-toggle:not(.open) span:last-child { opacity: 0; transform: translate3d(0, 100%, 0); }
  .setup-toggle.open span:first-child { opacity: 0; transform: translate3d(0, -100%, 0); }
  @media (prefers-reduced-motion: reduce) { span { transition: none; transform: none !important; } }
</style>
