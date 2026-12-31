<script lang="ts">
  import UpdateProgressBar from '../../UpdateProgressBar.svelte';
  import type { CatchUpView } from './deviceState';

  /** How far a sync is that is much bigger than normal. `plain` where the text says it already. */
  let { view, name, plain = false }: { view: CatchUpView; name: string; plain?: boolean } = $props();
</script>

<div class="catch-up">
  {#if !view.paused}
    <UpdateProgressBar value={view.value} label={view.done ? `Caught up with ${name}` : `Catching up with ${name}`} />
  {/if}
  {#if !plain}<p role={view.done ? 'status' : undefined}>{view.text}</p>{/if}
</div>

<style>
  .catch-up { display: grid; gap: 6px; max-width: 420px; }
  p { color: var(--ink-mute); font-size: var(--fs-small); font-variant-numeric: tabular-nums; line-height: 1.5; margin: 0; }
</style>
