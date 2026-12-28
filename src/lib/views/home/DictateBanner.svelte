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
</div>

<style>
  /* Dark in every theme, like the pill it stands for. `--hero-accent` is the accent as it reads on that. */
  .dictate-banner {
    position: relative;
    isolation: isolate;
    display: flex;
    align-items: center;
    gap: var(--s-4);
    min-height: 46px;
    margin-bottom: 14px;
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
    background: radial-gradient(70% 240% at 100% 50%, color-mix(in srgb, var(--hero-accent) 22%, transparent), transparent 72%);
    opacity: 0;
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
  .hint.away :global(kbd) { border-color: color-mix(in srgb, var(--hero-accent) 70%, transparent); background: color-mix(in srgb, var(--hero-accent) 34%, transparent); box-shadow: 0 0 0 rgb(255 255 255 / 0%); transform: translateY(1px); }

  .now { margin: 0 0 0 auto; color: rgb(255 255 255 / 78%); font-size: 13px; line-height: 20px; white-space: nowrap; }
  .now span { display: block; }

  @keyframes key-press { 45% { box-shadow: 0 0 0 rgb(255 255 255 / 0%); transform: translateY(1px); } }

  @media (prefers-reduced-motion: no-preference) {
    [data-press='intro'] .hint :global(kbd) { animation: key-press 340ms var(--ui-ease-out) 420ms; }
    [data-press='intro'] .hint :global(kbd:nth-of-type(2)) { animation-delay: 490ms; }
    [data-press='intro'] .hint :global(kbd:nth-of-type(3)) { animation-delay: 560ms; }
    [data-press='intro'] .hint :global(kbd:nth-of-type(4)) { animation-delay: 630ms; }
  }
  @media (hover: hover) and (prefers-reduced-motion: no-preference) {
    [data-press='hover'] .hint :global(kbd) { animation-name: hover-press; animation-duration: 340ms; animation-timing-function: var(--ui-ease-out); }
  }
  @keyframes hover-press { 45% { box-shadow: 0 0 0 rgb(255 255 255 / 0%); transform: translateY(1px); } }
  @media (prefers-reduced-motion: reduce) {
    .hint :global(kbd) { transition: none; }
  }
</style>
