<script lang="ts">
  import { icons } from '../icons';

  /**
   * "Copied", said with the logo: its bars speak once in the voice color, then settle into a check that draws itself.
   * Mount it when something was copied and remove it again after a moment.
   */
  const BARS = [0.45, 0.8, 1, 0.65, 0.35];
</script>

<span class="copied-mark">
  <span class="stage" aria-hidden="true">
    <span class="bars">{#each BARS as height, index (index)}<i style:--h={height} style:--i={index}></i>{/each}</span>
    <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">{@html icons.check}</svg>
  </span>
  <span class="word">Copied</span>
</span>

<style>
  .copied-mark { display: inline-flex; align-items: center; gap: 5px; color: var(--voice-ink, var(--voice)); font-weight: 600; }
  .stage { position: relative; display: block; width: 15px; height: 15px; }
  .bars { position: absolute; inset: 0; display: flex; align-items: center; justify-content: space-between; }
  .bars i { width: 2px; height: 15px; border-radius: 1px; background: currentColor; transform: scaleY(0); animation: copied-bar 380ms calc(100ms + var(--i) * 32ms) var(--ui-ease-out) both; }
  svg { position: absolute; inset: 0; }
  svg :global(polyline) { stroke-dasharray: 23; animation: copied-check 260ms 470ms var(--ui-ease-out) both; }
  .word { animation: copied-word 320ms 330ms var(--ui-ease-out) both; }
  @keyframes copied-bar { 0%, 100% { transform: scaleY(0); } 45% { transform: scaleY(var(--h)); } }
  @keyframes copied-check { from { stroke-dashoffset: 23; } }
  @keyframes copied-word { from { opacity: 0; transform: translateX(-6px); } }

  @media (prefers-reduced-motion: reduce) {
    .bars { display: none; }
    svg :global(polyline) { animation: none; }
    .word { animation: none; }
  }
</style>
