<script lang="ts">
  import { scopedThemeStyle, type ScopedLook } from '../../themeScope';
  import AppMiniature from './AppMiniature.svelte';

  let {
    look = null,
    other = null,
  }: {
    look?: ScopedLook | null;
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
  .theme-preview { contain: content; overflow: hidden; position: relative; }
  .other { clip-path: polygon(78% 0, 100% 0, 100% 100%, 46% 100%); inset: 0; position: absolute; }
</style>
