<script module lang="ts">
  const waiting: (() => void)[] = [];

  /** Draws a few waiting pictures in each frame, so a page full of them opens at once. */
  function drawSome() {
    for (const draw of waiting.splice(0, 3)) draw();
    if (waiting.length) requestAnimationFrame(drawSome);
  }

  function drawLater(draw: () => void) {
    if (waiting.push(draw) === 1) requestAnimationFrame(drawSome);
    return () => {
      const index = waiting.indexOf(draw);
      if (index >= 0) waiting.splice(index, 1);
    };
  }
</script>

<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { scopedThemeStyle, type ScopedLook } from '../../themeScope';
  import AppMiniature, { type MiniatureScreen } from './AppMiniature.svelte';

  let {
    look = null,
    other = null,
    screen = 'home',
    cut = false,
    later = false,
  }: {
    /** Leave out to follow the window as it is now. */
    look?: ScopedLook | null;
    /** Shown across a diagonal, for a mode that can be either. */
    other?: ScopedLook | null;
    screen?: MiniatureScreen;
    cut?: boolean;
    /** For pictures that start out of view: they show their page color first and are drawn in the next frames. */
    later?: boolean;
  } = $props();

  let drawn = $state(untrack(() => !later));
  onMount(() => (drawn ? undefined : drawLater(() => (drawn = true))));
</script>

<div class="theme-preview" style={look ? scopedThemeStyle(look) : undefined}>
  <AppMiniature {screen} {cut} blank={!drawn} />
  {#if other}
    <div class="other" style={scopedThemeStyle(other)}><AppMiniature {screen} {cut} /></div>
  {/if}
</div>

<style>
  /* No content-visibility: these never change while scrolling, and laying them out again on the way past costs more. */
  .theme-preview { contain: content; overflow: hidden; position: relative; }
  .other { clip-path: polygon(62% 0, 100% 0, 100% 100%, 38% 100%); inset: 0; position: absolute; }
</style>
