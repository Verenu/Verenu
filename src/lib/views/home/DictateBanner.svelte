<script module lang="ts">
  import { listen } from '../../tauri';

  type Phase = 'ready' | 'listening' | 'writing';
  const PHASES: Record<string, Phase> = {
    recording: 'listening', handsfree: 'listening',
    processing: 'writing', transcribing: 'writing', loading_local_model: 'writing', loading_model: 'writing',
  };

  // The keys show themselves once per run of the app, not on every visit.
  let introduced = false;
  // Followed from the first visit on, so coming back to Home in the middle of a dictation shows it.
  let phase = $state<Phase>('ready');
  let following = false;

  function follow() {
    if (following) return;
    following = true;
    const hear = ({ payload }: { payload: { state?: string } | null }) => { phase = PHASES[payload?.state ?? ''] ?? 'ready'; };
    // A dev session has no pill window, so it names the state in an event of its own.
    for (const event of ['pill-snapshot', 'verenu:pill-state']) listen<{ state?: string } | null>(event, hear).catch(() => { following = false; });
  }
</script>

<script lang="ts">
  import { onMount } from 'svelte';
  import { fly } from 'svelte/transition';
  import { quartOut } from 'svelte/easing';
  import { MOTION_MS, MOTION_PX, motionMs, motionPx } from '../../motion';
  import DictateHint from './DictateHint.svelte';

  /** The shortcut, kept in view on Home. While someone dictates, it says so and the keys stay down. */
  let { keyLabels, android = false }: { keyLabels: string[]; android?: boolean } = $props();

  /** Why the keys press themselves: to show they are keys, or to answer the mouse. Never again just because a dictation ended. */
  let press = $state<'intro' | 'hover' | null>(introduced ? null : 'intro');
  introduced = true;

  onMount(follow);
  $effect(() => { if (phase !== 'ready') press = null; });

  const rise = (node: Element) => fly(node, { y: motionPx(MOTION_PX.nudge), duration: motionMs(MOTION_MS.base), easing: quartOut });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="dictate-banner" data-phase={phase} data-press={press} onpointerenter={() => { if (phase === 'ready') press = 'hover'; }} onpointerleave={() => { press = null; }}>
  <h2 class="hint" class:away={phase !== 'ready'}><DictateHint {keyLabels} {android} /></h2>
  <p class="now" role="status">{#if phase !== 'ready'}{#key phase}<span in:rise>{phase === 'listening' ? 'Listening' : 'Writing it down'}</span>{/key}{/if}</p>
  <span class="voice" aria-hidden="true">{#each [0.4, 0.75, 1, 0.6, 0.35] as height, i (i)}<i style:--h={height} style:--i={i}></i>{/each}</span>
</div>

<style>
  /* A typed number, so the bar and its corners move through the same values. */
  @property --tall { syntax: '<number>'; inherits: false; initial-value: 1; }

  /* Dark in every theme, like the pill it stands for. */
  .dictate-banner {
    position: relative;
    isolation: isolate;
    display: flex;
    align-items: center;
    gap: var(--s-4);
    min-height: 46px;
    margin-bottom: 20px;
    padding: 0 18px;
    overflow: hidden;
    border: 1px solid color-mix(in srgb, var(--line) 70%, transparent);
    border-radius: var(--r-lg);
    background: var(--arm-950);
    color: #fff;
  }
  .dictate-banner::before {
    content: '';
    position: absolute;
    z-index: -1;
    inset: 0;
    background: radial-gradient(90% 260% at 96% -40%, color-mix(in srgb, var(--voice) 38%, transparent), transparent 68%);
    opacity: 0.55;
    transition: opacity 420ms var(--ui-ease-out);
  }
  .dictate-banner:not([data-phase='ready'])::before { opacity: 1; }

  .hint { margin: 0; color: inherit; font-size: 14px; font-weight: 500; letter-spacing: -0.01em; line-height: 26px; transition: opacity var(--ui-duration-base) var(--ui-ease-out); }
  .hint :global(kbd) {
    display: inline-block;
    margin-inline: 1px;
    padding: 0 7px;
    border-color: rgb(255 255 255 / 20%);
    background: rgb(255 255 255 / 11%);
    box-shadow: 0 2px 0 rgb(255 255 255 / 16%);
    color: #fff;
    font-size: 11.5px;
    line-height: 19px;
    transform: translateY(-1px);
    transition: transform 160ms var(--ui-ease-out), box-shadow 160ms var(--ui-ease-out), background-color 160ms var(--ui-ease-out), border-color 160ms var(--ui-ease-out);
  }
  .hint :global(kbd:nth-of-type(2)) { animation-delay: 70ms; transition-delay: 45ms; }
  .hint :global(kbd:nth-of-type(3)) { animation-delay: 140ms; transition-delay: 90ms; }
  .hint :global(kbd:nth-of-type(4)) { animation-delay: 210ms; transition-delay: 135ms; }

  /* Held down for as long as the shortcut is. */
  .hint.away :global(kbd) { border-color: color-mix(in srgb, var(--voice) 70%, transparent); background: color-mix(in srgb, var(--voice) 34%, transparent); box-shadow: 0 0 0 rgb(255 255 255 / 0%); transform: translateY(1px); }

  .now { margin: 0 0 0 auto; color: rgb(255 255 255 / 78%); font-size: 13px; line-height: 20px; white-space: nowrap; }
  .now span { display: block; }

  .voice { display: flex; align-items: center; gap: 3px; height: 18px; }
  /* The corners are divided by the scale, so a short bar has the same round ends as a tall one. */
  .voice i { --tall: calc(var(--h) * 0.72); width: 3px; height: 18px; border-radius: 1.5px / calc(1.5px / var(--tall)); background: #fff; opacity: 0.42; transform: scaleY(var(--tall)); transition: --tall 260ms calc(var(--i) * 24ms) var(--ui-ease-out), opacity 260ms var(--ui-ease-out); }
  [data-phase='listening'] .voice i { background: color-mix(in srgb, var(--voice) 70%, #fff); opacity: 1; animation: speak 900ms calc(var(--i) * -170ms) ease-in-out infinite alternate; }
  [data-phase='writing'] .voice i { --tall: 0.2; opacity: 0.9; }
  @keyframes speak { 0% { --tall: 0.24; } 55% { --tall: var(--h); } 100% { --tall: calc(var(--h) * 0.5); } }
  @keyframes key-press { 45% { box-shadow: 0 0 0 rgb(255 255 255 / 0%); transform: translateY(1px); } }

  @media (prefers-reduced-motion: no-preference) {
    [data-press='intro'] .hint :global(kbd) { animation: key-press 340ms var(--ui-ease-out) 420ms; }
    [data-press='intro'] .hint :global(kbd:nth-of-type(2)) { animation-delay: 490ms; }
    [data-press='intro'] .hint :global(kbd:nth-of-type(3)) { animation-delay: 560ms; }
    [data-press='intro'] .hint :global(kbd:nth-of-type(4)) { animation-delay: 630ms; }
  }
  @media (hover: hover) and (prefers-reduced-motion: no-preference) {
    [data-press='hover'] .hint :global(kbd) { animation-name: hover-press; animation-duration: 340ms; animation-timing-function: var(--ui-ease-out); }
    .dictate-banner[data-phase='ready']:hover .voice i { --tall: var(--h); opacity: 0.8; }
  }
  @keyframes hover-press { 45% { box-shadow: 0 0 0 rgb(255 255 255 / 0%); transform: translateY(1px); } }
  @media (prefers-reduced-motion: reduce) {
    .voice i { animation: none !important; transition: none; }
    .hint :global(kbd) { transition: none; }
  }
</style>
