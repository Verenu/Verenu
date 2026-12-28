<script lang="ts">
  import { onMount } from 'svelte';
  import { DEFAULT_PILL_EDGE, PILL_EDGES, normalizePillEdge, type PillEdge } from '../../pill/edge';
  import { ANCHORS } from '../../pill/layout';
  import { createSprings, FEELS } from '../../pill/springs';
  import { saveSetting } from '../../settings';
  import { invoke, listen } from '../../tauri';
  import Callout from '../Callout.svelte';

  let edge = $state<PillEdge>(DEFAULT_PILL_EDGE);
  let supported = $state(true);
  let error = $state('');
  let group: HTMLElement | null = $state(null);
  let version = 0;

  /* The mark moves with the pill's own springs, so the two make the same trip. */
  const LONG = 34;
  const SHORT = 12;
  const INSET = 8;
  const BARS = [4, 5, 7, 5, 4];
  const AX = 0, AY = 1, TURN = 2;
  const springs = createSprings(3, FEELS);
  springs.near.fill(0.002);
  let pose = $state([0.5, 1, 0]);
  let width = $state(0);
  let height = $state(0);
  let frame = 0;
  let placed = false;

  /** The middle of the mark, which takes up less or more room along an axis as it turns. */
  const middle = (at: number, room: number, share: number) => {
    const size = SHORT + Math.abs(share) * (LONG - SHORT);
    return INSET + at * (room - INSET * 2 - size) + size / 2;
  };

  function moveMark(to: PillEdge) {
    springs.aim(AX, ANCHORS[to][0], 'fly');
    springs.aim(AY, ANCHORS[to][1], 'fly');
    springs.aim(TURN, to === 'left' || to === 'right' ? Math.PI / 2 : 0, 'fly');
    if (!placed || matchMedia('(prefers-reduced-motion: reduce)').matches) {
      springs.target.forEach((value, i) => springs.snap(i, value));
      pose = Array.from(springs.position);
      placed = true;
      return;
    }
    if (frame) return;
    let before = performance.now();
    const step = (now: number) => {
      const still = springs.advance(Math.min(50, Math.max(1, now - before)) / 1000);
      before = now;
      pose = Array.from(springs.position);
      frame = still ? 0 : requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
  }
  // The first position is not a choice, so nothing flies while the page opens.
  let ready = $state(false);
  $effect(() => {
    if (!ready) placed = false;
    moveMark(edge);
  });

  async function refresh() {
    const started = ++version;
    try {
      const stored = normalizePillEdge(await invoke('get_setting', { key: 'pill_edge' }));
      if (started === version) edge = stored;
    } catch (err) {
      console.error('read pill_edge failed:', err);
    }
  }

  // The backend moves the pill as soon as it has saved, also in the middle of a dictation.
  async function choose(next: PillEdge) {
    if (next === edge || !supported) return;
    const previous = edge;
    const started = ++version;
    edge = next;
    error = '';
    try {
      await saveSetting('pill_edge', next);
    } catch (err) {
      console.error('save pill_edge failed:', err);
      if (started === version) edge = previous;
      error = 'Could not save the pill position.';
    }
  }

  function onkeydown(event: KeyboardEvent) {
    const next = ({ ArrowUp: 'top', ArrowDown: 'bottom', ArrowLeft: 'left', ArrowRight: 'right' } as const)[event.key as 'ArrowUp'];
    if (!next) return;
    event.preventDefault();
    group?.querySelector<HTMLElement>(`[data-edge="${next}"]`)?.focus();
    void choose(next);
  }

  onMount(() => {
    void refresh().then(() => { ready = true; });
    invoke<boolean>('pill_placement_support')
      .then((value) => { supported = value !== false; })
      .catch(() => {});
    const unlisten = listen<string[] | null>('verenu:agent-settings-changed', (event) => {
      if (!event.payload || event.payload.includes('pill_edge')) void refresh();
    });
    return () => { cancelAnimationFrame(frame); void unlisten.then((stop) => stop()); };
  });
</script>

<!-- Arrow keys go to the edge they point at, so the diagram works like it looks. -->
<div class="picker" class:unsupported={!supported} data-setting-target="appearance-pill-edge">
  <div bind:this={group} bind:clientWidth={width} bind:clientHeight={height} class="screen" role="radiogroup" aria-label="Pill position" tabindex="-1" {onkeydown}>
    <span class="window" aria-hidden="true"><i></i><b></b><b></b><b class="short"></b></span>
    <span
      class="mark" aria-hidden="true"
      style:transform="translate({middle(pose[AX], width, Math.cos(pose[TURN])) - LONG / 2}px, {middle(pose[AY], height, Math.sin(pose[TURN])) - SHORT / 2}px) rotate({pose[TURN]}rad)"
    >{#each BARS as length, i (i)}<i style:height="{length}px"></i>{/each}</span>
    {#each PILL_EDGES as option (option.id)}
      <button
        type="button"
        class="spot {option.id}"
        class:selected={option.id === edge}
        data-edge={option.id}
        role="radio"
        aria-label={option.label}
        aria-checked={option.id === edge}
        aria-disabled={!supported}
        tabindex={option.id === edge ? 0 : -1}
        onclick={() => void choose(option.id)}
      ><span></span></button>
    {/each}
  </div>
</div>
{#if !supported}
  <Callout severity="info" compact>This desktop decides where the pill goes. Position works on Hyprland, X11, Windows, and macOS.</Callout>
{:else if error}
  <Callout severity="error" compact>{error}</Callout>
{/if}

<style>
  .picker { padding: var(--s-4); display: grid; place-items: center; }
  .unsupported { opacity: var(--ui-disabled-opacity); }
  .screen {
    --mark-long: 34px;
    --mark-short: 12px;
    position: relative;
    width: min(100%, 300px);
    aspect-ratio: 16 / 9;
    border-radius: var(--r-md);
    border: 1px solid var(--line-strong);
    background: var(--paper-2);
    overflow: hidden;
  }
  .screen:focus { outline: none; }
  .window {
    position: absolute; inset: 24% 22%; padding: 12px;
    display: grid; align-content: start; gap: 7px;
    border: 1px solid var(--line); border-radius: var(--r-xs); background: var(--bg-elev);
  }
  .window i, .window b { height: 4px; border-radius: 2px; background: var(--line); }
  .window i { width: 34%; background: var(--line-strong); }
  .window .short { width: 62%; }

  .spot { position: absolute; display: grid; place-items: center; padding: 0; border: 0; background: transparent; border-radius: var(--r-sm); }
  .spot.top, .spot.bottom { left: 50%; width: 84px; height: 32px; margin-left: -42px; }
  .spot.left, .spot.right { top: 50%; width: 36px; height: 76px; margin-top: -38px; }
  .spot.top { top: 0; } .spot.bottom { bottom: 0; } .spot.left { left: 0; } .spot.right { right: 0; }
  .spot span {
    width: var(--mark-long); height: var(--mark-short); border-radius: var(--r-full);
    border: 1px dashed var(--ink-faint); opacity: 0.75;
    transition: opacity var(--ui-duration-fast) var(--ui-ease-out), background-color var(--ui-duration-fast) var(--ui-ease-out);
  }
  .spot.left span, .spot.right span { width: var(--mark-short); height: var(--mark-long); }
  .spot:hover:not(.selected) span { opacity: 1; background: var(--control-hover); }
  .spot.selected span { opacity: 0; }
  .spot:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  .spot:not([aria-disabled='true']) { cursor: pointer; }

  .mark {
    position: absolute; left: 0; top: 0; display: flex; align-items: center; justify-content: center; gap: 2px;
    width: var(--mark-long); height: var(--mark-short); pointer-events: none;
    border: 1px solid var(--pill-line); border-radius: var(--r-full); background: var(--pill-bg);
  }
  .mark i { width: 2px; border-radius: 1px; background: var(--pill-bar); }
</style>
