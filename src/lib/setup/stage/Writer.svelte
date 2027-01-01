<script lang="ts">
  import { onMount } from 'svelte';
  import type { LivingMark } from './mark';
  /** The five bars close up into a cursor, and the cursor uncovers these words as it passes over them. */
  let { text, mark, auto = false, hold = 900, ondone }: { text: string; mark: LivingMark; auto?: boolean; hold?: number; ondone?: () => void } = $props();
  const words = $derived(text.split(' '));
  let spans: HTMLElement[] = $state([]);
  let written = $state(false);
  let alive = true;
  const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

  export async function write() {
    if (!mark.reduced) {
      let current = -1;
      let done = 0;
      const uncover = () => {
        if (!alive) return;
        const x = mark.barX(2);
        for (let i = done; i <= current; i++) {
          const r = spans[i].getBoundingClientRect();
          const left = r.bottom < spans[current].getBoundingClientRect().top + 2 ? 0 : 1 - (x - r.left) / r.width; // a line above is finished
          if (left <= 0) { spans[i].style.clipPath = 'none'; if (done === i) done++; }
          else if (left < 1) spans[i].style.clipPath = `inset(-20% ${left * 100}% -20% 0)`;
        }
        if (!written) requestAnimationFrame(uncover);
      };
      mark.set({ kind: 'caret', el: spans[0], edge: 'start' });
      await wait(430);
      if (!alive) return;
      requestAnimationFrame(uncover);
      for (let i = 0; i < words.length && alive; i++) {
        if (i && spans[i].offsetTop > spans[i - 1].offsetTop) {
          mark.set({ kind: 'caret', el: spans[i], edge: 'start' });
          for (let n = 0; n < 30 && alive && Math.abs(mark.barX(2) - spans[i].getBoundingClientRect().left) > 6; n++) await wait(16);
        }
        if (!alive) return;
        current = i;
        mark.set({ kind: 'caret', el: spans[i], edge: 'end' });
        await wait(34 + words[i].length * 11);
      }
      await wait(160);
    }
    if (!alive) return;
    written = true;
    mark.set({ kind: 'caret', el: spans[words.length - 1], edge: 'end' });
    await wait(hold);
    if (alive) ondone?.();
  }
  onMount(() => { if (auto) void write(); return () => { alive = false; }; });
</script>

<div class:written>{#each words as word, i (i)}<span bind:this={spans[i]}>{word}</span>{' '}{/each}</div>

<style>
  span { display: inline-block; clip-path: inset(0 100% 0 0); }
  .written span { clip-path: none !important; }
</style>
