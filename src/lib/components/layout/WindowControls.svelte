<script lang="ts">
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import Icon from '../Icon.svelte';

  let { minimize = false, maximize = false }: { minimize?: boolean; maximize?: boolean } = $props();

  const run = (action: 'minimize' | 'toggleMaximize' | 'close') => {
    getCurrentWindow()[action]().catch((error) => console.error(`Window ${action} failed:`, error));
  };
</script>

<!-- Page content scrolls under this corner, so it needs an opaque backing. -->
<div class="window-controls" role="group" aria-label="Window">
  {#if minimize}
    <button type="button" aria-label="Minimize" onclick={() => run('minimize')}><Icon name="minus" /></button>
  {/if}
  {#if maximize}
    <button type="button" aria-label="Maximize or restore" onclick={() => run('toggleMaximize')}><Icon name="square" size={13} /></button>
  {/if}
  <button type="button" class="close" aria-label="Close window" onclick={() => run('close')}><Icon name="close" /></button>
</div>

<style>
  .window-controls {
    position: absolute;
    z-index: 60;
    top: 0;
    right: 0;
    display: flex;
    align-items: center;
    box-sizing: border-box;
    height: var(--native-titlebar-height, 36px);
    padding: 0 6px;
  }
  /* Solid behind the buttons, fading out inside its own box so it never cuts into the page below. */
  .window-controls::before {
    content: '';
    position: absolute;
    z-index: -1;
    inset: 0 0 0 -20px;
    background: var(--paper);
    -webkit-mask: linear-gradient(to right, transparent, #000 20px), linear-gradient(to top, transparent, #000 6px);
    -webkit-mask-composite: source-in;
    mask: linear-gradient(to right, transparent, #000 20px), linear-gradient(to top, transparent, #000 6px);
    mask-composite: intersect;
    pointer-events: none;
    transition: opacity 160ms var(--ui-ease-out);
  }
  /* A dialog dims the page but not these buttons, so the backing would glow in the corner. */
  :global(body:has(> .ui-modal-backdrop)) .window-controls::before { opacity: 0; }
  button {
    display: grid;
    place-items: center;
    width: 32px;
    height: 28px;
    padding: 0;
    border: 0;
    border-radius: var(--r-sm);
    background: transparent;
    color: var(--ink-mute);
    transition: background-color var(--ui-duration-fast), color var(--ui-duration-fast);
  }
  button:hover { background: var(--control-hover); color: var(--ink); }
  button:active { background: var(--control-active); }
  .close:hover { background: var(--danger-bg); color: var(--danger); }
</style>
