<script lang="ts">
  import { fly } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import { appStore } from '../../stores';
  import { motionMs } from '../../motion';
  import { isMac } from '../../platform';
  import { activeNightlyArt } from '../../nightlyArt/availability';
  import LogoMark from './LogoMark.svelte';

  /** On macOS this is the title bar, so the logo and the name drag the window too. */
  const drag = isMac ? 'deep' : '';
</script>

<div class="brand" data-tauri-drag-region={drag}>
  <div class="brand-mark" data-tauri-drag-region={drag}><LogoMark /></div>
  <div class="brand-name" data-tauri-drag-region={drag}>
    <span>Verenu</span>
    {#if appStore.betaUpdatesEnabled && !activeNightlyArt()}
      <span class="beta-marker" aria-label="Beta updates enabled" in:fly|global={{ y: -4, duration: motionMs(180), easing: cubicOut }} out:fly|global={{ y: -5, duration: motionMs(220), easing: cubicOut }}>BETA</span>
    {/if}
  </div>
</div>

<style>
  .brand { min-height: var(--native-titlebar-height, 32px); padding: calc(16px + var(--traffic-lights, 0px)) 18px 0 16px; display: flex; align-items: center; gap: 6px; }
  .brand-mark { width: 24px; height: 20px; color: var(--live); }
  .brand-mark :global(svg) { display: block; }
  .brand-name { font-family: var(--serif); font-size: 17px; letter-spacing: -0.015em; font-weight: 500; color: var(--ink); white-space: nowrap; display: flex; align-items: flex-end; gap: 2px; }
  .beta-marker { font-family: var(--sans); font-size: 8.5px; font-weight: 750; letter-spacing: 0.08em; line-height: 1; color: var(--focus); position: relative; top: -5px; }
</style>
