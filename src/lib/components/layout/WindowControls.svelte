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
    background: var(--paper);
    border-bottom-left-radius: var(--r-md);
  }
  .window-controls::before,
  .window-controls::after {
    content: '';
    position: absolute;
    pointer-events: none;
  }
  .window-controls::before { top: 0; bottom: 0; right: 100%; width: 20px; background: linear-gradient(to left, var(--paper), transparent); }
  .window-controls::after { top: 100%; left: -20px; right: 0; height: 10px; background: linear-gradient(to bottom, var(--paper), transparent); }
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
