<script lang="ts">
  import { onMount } from 'svelte';
  import { fade } from 'svelte/transition';
  import { MOTION_MS, motionMs, reducedMotionEnabled } from '../motion';
  import { moonlitLake } from './moonlitLake';

  let { color }: { color: string } = $props();

  const picture = moonlitLake();

  /** The last ripple settles just before this. */
  const PLAY_MS = 14_500;
  /** Dictating moves focus in and out all day, and the lake should not move every time. */
  const REST_MS = 5 * 60_000;
  let moving = $state(false);
  let playedAt = -Infinity;
  let timer: ReturnType<typeof setTimeout> | undefined;

  function play() {
    if (reducedMotionEnabled() || performance.now() - playedAt < REST_MS) return;
    playedAt = performance.now();
    moving = true;
    clearTimeout(timer);
    timer = setTimeout(() => { moving = false; }, PLAY_MS);
  }

  onMount(() => {
    if (document.hasFocus()) play();
    return () => clearTimeout(timer);
  });
</script>

<svelte:window onfocus={play} />

<div class="nightly-art" class:moving style:--night={color} aria-hidden="true" transition:fade={{ duration: motionMs(MOTION_MS.base) }}>
  <div class="layer">{@html picture.still}</div>
  <div class="layer">{@html picture.moving}</div>
</div>

<style>
  /* Under the sidebar's rows and their highlight, and gone before the second row. */
  .nightly-art {
    --fade: linear-gradient(to top, transparent, rgb(0 0 0 / 0.08) 9px, rgb(0 0 0 / 0.28) 20px, rgb(0 0 0 / 0.58) 33px, rgb(0 0 0 / 0.86) 46px, #000 58px);
    position: absolute;
    z-index: -1;
    inset: 0 0 auto;
    height: calc(88px + var(--traffic-lights, 0px));
    overflow: hidden;
    pointer-events: none;
    -webkit-mask-image: var(--fade);
    mask-image: var(--fade);

    /* Moonlight on a pale morning. Every color is the accent with another lightness and strength. */
    --sky-top: oklch(from var(--night) 0.86 calc(c * 0.36) h);
    --sky: oklch(from var(--night) 0.905 calc(c * 0.26) h);
    --sky-low: oklch(from var(--night) 0.965 calc(c * 0.12) h);
    --halo: #fff;
    --star: #fff;
    --moon: #fff;
    --moon-edge: oklch(from var(--night) 0.975 calc(c * 0.06) h);
    --sea: oklch(from var(--night) 0.89 calc(c * 0.2) h);
    --far: oklch(from var(--night) 0.83 calc(c * 0.3) h);
    --far-low: oklch(from var(--night) 0.9 calc(c * 0.2) h);
    --far-lit: oklch(from var(--night) 0.93 calc(c * 0.14) h);
    --hills: oklch(from var(--night) 0.77 calc(c * 0.36) h);
    --hills-low: oklch(from var(--night) 0.84 calc(c * 0.28) h);
    --hills-lit: oklch(from var(--night) 0.87 calc(c * 0.24) h);
    --mist: oklch(from var(--night) 0.97 calc(c * 0.08) h);
    --trees-far: oklch(from var(--night) 0.68 calc(c * 0.42) h);
    --trees-middle: oklch(from var(--night) 0.7 calc(c * 0.38) h);
    --near: oklch(from var(--night) 0.47 calc(c * 0.42) h);
    --rim: #fff;
    --water-far: oklch(from var(--night) 0.93 calc(c * 0.18) h);
    --water: oklch(from var(--night) 0.89 calc(c * 0.24) h);
    --water-near: oklch(from var(--night) 0.94 calc(c * 0.1) h);
    --calm: oklch(from var(--night) 0.975 calc(c * 0.08) h);
  }

  :global(:root[data-theme='dark']) .nightly-art {
    --sky-top: oklch(from var(--night) 0.17 calc(c * 0.3) h);
    --sky: oklch(from var(--night) 0.25 calc(c * 0.46) h);
    --sky-low: oklch(from var(--night) 0.4 calc(c * 0.55) calc(h + 2));
    --halo: oklch(from var(--night) 0.8 calc(c * 0.4) h);
    --star: oklch(from var(--night) 0.97 calc(c * 0.08) h);
    --moon: oklch(from var(--night) 0.965 calc(c * 0.09) h);
    --moon-edge: oklch(from var(--night) 0.87 calc(c * 0.2) h);
    --sea: oklch(from var(--night) 0.74 calc(c * 0.26) h);
    --far: oklch(from var(--night) 0.36 calc(c * 0.46) h);
    --far-low: oklch(from var(--night) 0.38 calc(c * 0.5) calc(h + 2));
    --far-lit: oklch(from var(--night) 0.58 calc(c * 0.42) h);
    --hills: oklch(from var(--night) 0.255 calc(c * 0.38) h);
    --hills-low: oklch(from var(--night) 0.27 calc(c * 0.4) h);
    --hills-lit: oklch(from var(--night) 0.4 calc(c * 0.42) h);
    --mist: oklch(from var(--night) 0.5 calc(c * 0.46) calc(h + 2));
    --trees-far: oklch(from var(--night) 0.185 calc(c * 0.28) h);
    --trees-middle: oklch(from var(--night) 0.215 calc(c * 0.32) h);
    --near: oklch(from var(--night) 0.13 calc(c * 0.13) calc(h - 14));
    --rim: oklch(from var(--night) 0.82 calc(c * 0.25) h);
    --water-far: oklch(from var(--night) 0.36 calc(c * 0.5) calc(h + 2));
    --water: oklch(from var(--night) 0.235 calc(c * 0.42) h);
    --water-near: oklch(from var(--night) 0.17 calc(c * 0.26) h);
    --calm: oklch(from var(--night) 0.2 calc(c * 0.36) h);
  }

  /* Moves down with the logo it reflects. The sky above it is part of the drawing. */
  .layer { position: absolute; inset: var(--traffic-lights, 0px) 0 0; }
  /* Each on its own surface, so the detailed one under the ripples is painted once. */
  .moving .layer { will-change: transform; }
  .layer > :global(svg) { display: block; overflow: visible; }

  .nightly-art :global(:is(.star, .glint, .boat)) { transform-box: fill-box; transform-origin: center; }
  /* Plays through once and stops, so a window left open costs nothing. */
  @media (prefers-reduced-motion: no-preference) {
    .moving :global(.star) { animation: twinkle 4.5s ease-in-out calc(var(--i) * 0.6s) 2; }
    .moving :global(.glint) { animation: ripple 3.6s ease-in-out calc(var(--i) * 0.14s) 3; }
    .moving :global(.boat) { animation: rock 6s ease-in-out 2; }
  }
  @keyframes twinkle { 50% { opacity: 0.25; } }
  @keyframes ripple {
    35% { transform: translateX(0.7px) scaleX(0.86); }
    70% { transform: translateX(-0.6px) scaleX(1.08); }
  }
  @keyframes rock {
    30% { transform: translateY(0.35px) rotate(-1.2deg); }
    70% { transform: translateY(-0.25px) rotate(1deg); }
  }

  /* Only the bars fit in the narrow sidebar. */
  @media (max-width: 720px), (forced-colors: active) { .nightly-art { display: none; } }
</style>
