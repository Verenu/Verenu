<script lang="ts">
  import type { Snippet } from 'svelte';
  import { phone } from '../../phone/phone.svelte';
  import { isAndroid } from '../../platform';
  import DevicesCard from './DevicesCard.svelte';
  import DictateBanner from './DictateBanner.svelte';
  import { devicesOffer } from './devicesOffer.svelte';
  import { clear, come, settle } from './heroMotion';

  let { keyLabels, offerable, onadd, shortcut = true, groups }: {
    keyLabels: string[];
    offerable: boolean;
    onadd: () => void;
    shortcut?: boolean;
    groups?: Snippet;
  } = $props();
  const offer = $derived(offerable && devicesOffer.open);

  let hero = $state<HTMLElement | null>(null);
  $effect(() => devicesOffer.follow());

  function dismiss() {
    const focused = hero?.contains(document.activeElement);
    devicesOffer.dismiss();
    if (focused) hero?.focus({ preventScroll: true });
  }
</script>

{#if phone.on}
  {#if offer}<DevicesCard {onadd} ondismiss={devicesOffer.dismiss} />{/if}
{:else}
<div class="home-hero" bind:this={hero} tabindex="-1">
  {#if offer}
    <div class="offer" in:come out:clear><DevicesCard {onadd} ondismiss={dismiss} /></div>
  {:else if shortcut}
    <div class="keys" in:settle><DictateBanner {keyLabels} android={isAndroid} /></div>
  {/if}
  {@render groups?.()}
</div>
{/if}

<style>
  .home-hero { outline: none; }
  .home-hero:has(> *) { margin-bottom: 14px; }
  .keys { display: grid; }
  .home-hero > :global(.leaving) { position: absolute; inset: 0; z-index: 1; overflow: hidden; border-radius: var(--r-lg); pointer-events: none; }
  .home-hero > :global(.leaving .devices-card) { height: 100%; }
  .home-hero > :global(:is(.ui-card.leaving, .leaving .devices-card) > *) { opacity: 0; transition: opacity 90ms ease; }
  .keys:global(.settling) :global(.hint) { animation: hint-in 280ms var(--ui-ease-out) 190ms backwards; }
  @keyframes hint-in { from { opacity: 0; transform: translate3d(0, 6px, 0); } }
  .keys :global(.dictate-banner) { margin-bottom: 0; }
</style>
