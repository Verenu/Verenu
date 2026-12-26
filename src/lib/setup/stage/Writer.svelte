<script lang="ts">
  import { onMount } from 'svelte';
  import type { LivingMark } from './mark';
  /** The five bars close up into a cursor and leave these words behind them. */
  let { text, mark, auto = false, ondone }: { text: string; mark: LivingMark; auto?: boolean; ondone?: () => void } = $props();
  const words = $derived(text.split(' '));
  let spans: HTMLElement[] = $state([]);
  let shown = $state(0);
  let alive = true;
  const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

  export async function write() {
    if (!mark.reduced) {
      mark.set({ kind: 'caret', el: spans[0], edge: 'start' });
      await wait(400);
      for (let i = 0; i < words.length && alive; i++) {
        mark.set({ kind: 'caret', el: spans[i], edge: 'end' });
        shown = i + 1;
        await wait(34 + words[i].length * 10);
      }
    }
    if (!alive) return;
    shown = words.length;
    mark.set({ kind: 'caret', el: spans[words.length - 1], edge: 'end' });
    await wait(900);
    if (alive) ondone?.();
  }
  onMount(() => { if (auto) void write(); return () => { alive = false; }; });
</script>

<div>{#each words as word, i (i)}<span class:on={i < shown} bind:this={spans[i]}>{word}</span>{' '}{/each}</div>

<style>
  span { opacity: 0; }
  span.on { opacity: 1; transition: opacity 140ms ease; }
</style>
