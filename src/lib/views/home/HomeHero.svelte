<script lang="ts">
  import { quartOut } from 'svelte/easing';
  import { fade } from 'svelte/transition';
  import { MOTION_MS, motionMs, reducedMotionEnabled } from '../../motion';
  import { phone } from '../../phone/phone.svelte';
  import { isAndroid } from '../../platform';
  import DevicesCard from './DevicesCard.svelte';
  import DictateBanner from './DictateBanner.svelte';
  import { devicesOffer } from './devicesOffer.svelte';

  /** The place under the title. It holds the shortcut, and at first the offer to add a device. A phone has only the offer. */
  let { keyLabels, offerable, onadd }: { keyLabels: string[]; offerable: boolean; onadd: () => void } = $props();
  const offer = $derived(offerable && devicesOffer.open);

  let hero = $state<HTMLElement | null>(null);
  /** How tall the card was. The banner starts out as tall and settles into its own height. */
  let from = 0;
  $effect(() => devicesOffer.follow());
  $effect.pre(() => { if (!offer && hero) from = hero.offsetHeight; });

  /** Closing takes the button with it, so the focus moves to what takes its place. */
  function dismiss() {
    const focused = hero?.contains(document.activeElement);
    devicesOffer.dismiss();
    if (focused) hero?.focus({ preventScroll: true });
  }

  /** What the card says goes first. Then its surface clears, in the same shape as the banner underneath. */
  function clear(node: HTMLElement) {
    node.inert = true;
    node.classList.add('leaving');
    return { duration: motionMs(300), css: (t: number) => `opacity:${Math.min(1, t * 1.6)}` };
  }
  /** The card's shape turns dark and closes around the shortcut. */
  function settle(node: HTMLElement) {
    const to = node.offsetHeight;
    if (!from || reducedMotionEnabled()) return { duration: motionMs(MOTION_MS.base), css: (t: number) => `opacity:${t}` };
    const start = from;
    node.classList.add('settling');
    return { duration: 520, easing: quartOut, css: (t: number) => `height:${start + (to - start) * t}px` };
  }
</script>

{#if phone.on}
  {#if offer}<DevicesCard {onadd} ondismiss={devicesOffer.dismiss} />{/if}
{:else}
<div class="home-hero" bind:this={hero} tabindex="-1">
  {#if offer}
    <div class="offer" in:fade={{ duration: motionMs(MOTION_MS.base) }} out:clear><DevicesCard {onadd} ondismiss={dismiss} /></div>
  {:else}
    <div class="keys" in:settle><DictateBanner {keyLabels} android={isAndroid} /></div>
  {/if}
</div>
{/if}

<style>
  .home-hero { margin-bottom: 14px; outline: none; }
  .keys { display: grid; }
  .offer:global(.leaving) { position: absolute; inset: 0; z-index: 1; overflow: hidden; border-radius: var(--r-lg); pointer-events: none; }
  .offer:global(.leaving) :global(.devices-card) { height: 100%; }
  .offer:global(.leaving) :global(.devices-card > *) { opacity: 0; transition: opacity 90ms ease; }
  .keys:global(.settling) :global(.hint) { animation: hint-in 280ms var(--ui-ease-out) 190ms backwards; }
  @keyframes hint-in { from { opacity: 0; transform: translate3d(0, 6px, 0); } }
  .keys :global(.dictate-banner) { margin-bottom: 0; }
</style>
