<script lang="ts">
  import { untrack } from 'svelte';

  /**
   * What a dictation or a delete just did to a number of words, shown above it for a moment.
   * `deleted` counts all words deleted on this page so far. It changes together with `value`,
   * so a number that falls for another reason, such as a sync that corrects it, stays quiet.
   */
  let { value, deleted = 0, loaded = true }: { value: number; deleted?: number; loaded?: boolean } = $props();

  const HOLD_MS = 1800;
  let change = $state.raw<{ words: number; again: boolean } | null>(null);
  let last = untrack(() => (loaded ? value : null));
  let seen = untrack(() => deleted);
  let timer: ReturnType<typeof setTimeout> | undefined;

  function show(words: number) {
    // Several in a row add up in one place instead of piling up.
    const again = change !== null && Math.sign(change.words) === Math.sign(words);
    change = { words: again ? change!.words + words : words, again };
    clearTimeout(timer);
    timer = setTimeout(() => (change = null), HOLD_MS);
  }

  $effect(() => {
    if (!loaded) return;
    const [now, gone] = [value, deleted];
    untrack(() => {
      if (last !== null && now > last) show(now - last);
      else if (last !== null && now < last && gone > seen) show(-Math.min(last - now, gone - seen));
      last = now;
      seen = gone;
    });
  });
  $effect(() => () => clearTimeout(timer));
</script>

{#if change}{#key change}<span class="change ui-num" class:less={change.words < 0} class:again={change.again} aria-hidden="true">{change.words < 0 ? '−' : '+'}{Math.abs(change.words).toLocaleString()}</span>{/key}{/if}

<style>
  .change { position: absolute; right: var(--change-right, auto); bottom: var(--change-bottom, calc(100% - 7px)); left: var(--change-left, 11px); color: var(--voice-ink, var(--voice)); font-size: var(--fs-small); font-weight: 600; line-height: 1.2; white-space: nowrap; pointer-events: none; animation: change 1800ms var(--ui-ease-out) both; }
  .change.less { color: var(--danger); }
  /* It is there already, and only its number changes. */
  .change.again { animation-name: change-again; }
  @keyframes change { 0% { opacity: 0; transform: translateY(14px); } 16%, 70% { opacity: 1; transform: none; } 100% { opacity: 0; transform: translateY(-4px); } }
  @keyframes change-again { 0%, 70% { opacity: 1; transform: none; } 100% { opacity: 0; transform: translateY(-4px); } }
  @media (prefers-reduced-motion: reduce) { .change, .change.again { animation-name: change-still; } }
  @keyframes change-still { 0%, 100% { opacity: 0; } 16%, 70% { opacity: 1; } }
</style>
