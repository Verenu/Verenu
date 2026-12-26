<script lang="ts">
  import { scopedThemeStyle, type ScopedLook } from '../../themeScope';
  import AppMiniature from './AppMiniature.svelte';

  let {
    look = null,
    other = null,
  }: {
    /** Leave out to follow the window as it is now. */
    look?: ScopedLook | null;
    /** Shown across a diagonal, for a mode that can be either. */
    other?: ScopedLook | null;
  } = $props();
</script>

<div class="theme-preview" style={look ? scopedThemeStyle(look) : undefined}>
  <AppMiniature />
  {#if other}
    <div class="other" style={scopedThemeStyle(other)}><AppMiniature /></div>
  {/if}
</div>

<style>
  /* No content-visibility: these never change while scrolling, and laying them out again on the way past costs more. */
  .theme-preview { contain: content; overflow: hidden; position: relative; }
  .other { clip-path: polygon(62% 0, 100% 0, 100% 100%, 38% 100%); inset: 0; position: absolute; }
</style>
