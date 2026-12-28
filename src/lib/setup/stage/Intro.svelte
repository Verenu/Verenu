<script lang="ts">
  import { onMount } from 'svelte';
  import { fade } from 'svelte/transition';
  import type { LivingMark } from './mark';
  import Writer from './Writer.svelte';
  /** Three short scenes of the product happening. Nothing waits for them: the button below works throughout. */
  let { mark, size, small }: { mark: LivingMark; size: number; small: number } = $props();

  // A tilde marks what clean-up takes out: the "um"s, and what the speaker took back.
  const scenes = [
    { place: 'chat', said: "~um hey I'm ~uh ten minutes late ~um just order without me", written: "Hey, I'm ten minutes late. Just order without me." },
    { place: 'mail', said: 'hi Dana ~uh does ~Tuesday ~sorry Thursday work for you', written: 'Hi Dana, does Thursday work for you?' },
    { place: 'note', said: '~um eggs the good bread ~uh and coffee', written: 'Eggs, the good bread, and coffee.' },
  ];
  let at = $state(0);
  // svelte-ignore state_referenced_locally
  let open = $state(mark.reduced);
  let spoken = $state(0);
  let struck = $state(false);
  let taken = $state(false);
  let writer = $state<Writer>();
  let wordEls: HTMLElement[] = $state([]);
  const scene = $derived(scenes[at]);
  const said = $derived(scene.said.split(' ').map((w) => ({ text: w.replace('~', ''), stray: w[0] === '~' })));

  const pose = (kind: 'listen' | 'think') => mark.set({ kind, h: small });
  // Alone on the stage the logo is large. Beside a scene it keeps out of the way.
  // svelte-ignore state_referenced_locally
  let resting = $state<'' | 'alone' | 'beside'>(mark.reduced ? 'beside' : 'alone');
  $effect(() => { if (resting) mark.set({ kind: 'mark', h: resting === 'alone' ? size : small * 1.15 }); });

  onMount(() => {
    let alive = true;
    const wait = (ms: number) => new Promise<void>((r, stop) => setTimeout(() => (alive ? r() : stop('left')), ms));
    async function play() {
      await wait(1100);
      for (at = 0; ; at++) {
        spoken = 0; struck = false; taken = false; wordEls = []; open = true;
        resting = '';
        mark.level = 0.1;
        pose('listen');
        await wait(850);
        for (let i = 0; i < said.length; i++) {
          spoken = i + 1;
          const w = said[i];
          mark.level = w.stray ? 0.34 : 0.62 + (w.text.length % 4) * 0.12;
          mark.kick([2, 1, 3, 2, 0, 4][i % 6], 500);
          await wait(110 + w.text.length * 9);
          mark.level = 0.16;
          await wait(w.stray ? 150 : 60);
        }
        mark.level = 0;
        await wait(300);
        // Let go. What does not belong is crossed out first, then the rest falls into the bars.
        struck = true;
        pose('think');
        await wait(620);
        wordEls.forEach((el, i) => {
          if (!el) return;
          const r = el.getBoundingClientRect();
          const b = i % 5;
          el.style.setProperty('--dx', `${mark.barX(b) - r.left - r.width / 2}px`);
          el.style.setProperty('--dy', `${small * 0.7 + 26}px`);
          if (!said[i].stray) setTimeout(() => alive && mark.kick(b, 420), 170 + i * 22);
        });
        taken = true;
        await wait(760);
        await writer?.write();
        await wait(1700);
        if (at === scenes.length - 1) { resting = 'beside'; return; }
        resting = 'alone';
        open = false;
        await wait(620);
      }
    }
    if (!mark.reduced) play().catch(() => {});
    return () => { alive = false; mark.level = 0; };
  });
</script>

<div class="scene" role="img" aria-label="Someone says a rambling sentence out loud. It appears in a message, written neatly.">
  {#key at}
    <div class="place {scene.place}" class:open out:fade={{ duration: 160 }} aria-hidden="true">
      {#if scene.place === 'chat'}
        <p class="them">Are you close? We're about to order.</p>
      {:else if scene.place === 'mail'}
        <p class="row"><span>To</span>Dana</p>
        <p class="row"><span>Subject</span>Thursday</p>
      {:else}
        <p class="title">Groceries</p>
      {/if}
      <div class="field">
        {#if mark.reduced}{scene.written}{:else}<Writer bind:this={writer} text={scene.written} {mark} />{/if}
      </div>
    </div>
    <p class="said" aria-hidden="true">
      {#if !mark.reduced}{#each said as w, i (i)}<span class:on={i < spoken} class:stray={w.stray} class:struck class:taken style:--i={i} bind:this={wordEls[i]}>{w.text}</span>{' '}{/each}{/if}
    </p>
  {/key}
  <div style:height="{small * 1.2}px"></div>
</div>

<style>
  p { margin: 0; }
  .scene { position: absolute; inset: 56px 0 0; display: grid; grid-template: 1fr auto auto / minmax(0, clamp(400px, 32vw, 520px)); justify-content: center; padding-inline: 24px; }
  .place { grid-area: 1 / 1; align-self: center; min-height: 100px; font-size: clamp(15px, 1.05vw, 17px); line-height: 1.45; color: var(--ink); opacity: 0; transform: translate3d(0, 12px, 0); transition: opacity 280ms ease, transform 520ms var(--ui-ease-out); }
  .place.open { opacity: 1; transform: none; }
  .field { min-height: 1.45em; }
  .them { width: fit-content; background: var(--paper-3); border-radius: 18px 18px 18px 5px; padding: 8px 14px; margin-bottom: 12px; }
  .chat .field { border: 1px solid var(--line-strong); border-radius: 23px; padding: 10px 18px; background: var(--card); }
  .row { border-bottom: 1px solid var(--line); padding: 7px 0; }
  .row span { color: var(--ink-mute); display: inline-block; width: 74px; }
  .mail .field { padding-top: 12px; }
  .title { font-weight: 600; font-size: 21px; margin-bottom: 6px; }
  .note .field { border-top: 1px solid var(--line); padding-top: 10px; }
  .said { grid-area: 2 / 1; align-self: end; padding-inline: 19px; font-size: clamp(16px, 1.35vw, 20px); letter-spacing: -0.015em; line-height: 1.35; min-height: 2.7em; padding-bottom: 14px; color: var(--ink-soft); text-wrap: balance; }
  .said span { display: inline-block; opacity: 0; transform: translateY(6px); transition: opacity 160ms ease, transform 260ms var(--ui-ease-out); }
  .said span.on { opacity: 1; transform: none; }
  .said span.stray { position: relative; color: var(--ink-mute); }
  .said span.stray::after { content: ''; position: absolute; left: -1px; right: -1px; top: 54%; height: 2px; border-radius: 1px; background: var(--danger); transform: scaleX(0); transform-origin: 0 50%; transition: transform 240ms var(--ui-ease-out) calc(var(--i) * 22ms); }
  .said span.stray.struck::after { transform: none; }
  .said span.on.taken { opacity: 0; transform: translate(var(--dx), var(--dy)) scale(0.5); transition: opacity 300ms ease calc(80ms + var(--i) * 22ms), transform 420ms cubic-bezier(0.77, 0, 0.175, 1) calc(var(--i) * 22ms); }
  .said span.on.stray.taken { transform: translateY(-14px); transition: opacity 260ms ease, transform 420ms var(--ui-ease-out); }
  @media (max-width: 720px) { .place { font-size: 15px; } .field { min-height: 2.9em; } .chat .field { min-height: calc(2.9em + 20px); } .row { padding: 5px 0; } }
</style>
