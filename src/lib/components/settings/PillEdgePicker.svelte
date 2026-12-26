<script lang="ts">
  import { onMount } from 'svelte';
  import { DEFAULT_PILL_EDGE, PILL_EDGES, normalizePillEdge, type PillEdge } from '../../pill/edge';
  import { saveSetting } from '../../settings';
  import { invoke, listen } from '../../tauri';
  import Callout from '../Callout.svelte';

  let edge = $state<PillEdge>(DEFAULT_PILL_EDGE);
  let supported = $state(true);
  let error = $state('');
  let group: HTMLElement | null = $state(null);
  let version = 0;

  async function refresh() {
    const started = ++version;
    try {
      const stored = normalizePillEdge(await invoke('get_setting', { key: 'pill_edge' }));
      if (started === version) edge = stored;
    } catch (err) {
      console.error('read pill_edge failed:', err);
    }
  }

  // The backend plays a short preview on the chosen edge after it saves.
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
    void refresh();
    invoke<boolean>('pill_placement_support')
      .then((value) => { supported = value !== false; })
      .catch(() => {});
    const unlisten = listen<string[] | null>('verenu:agent-settings-changed', (event) => {
      if (!event.payload || event.payload.includes('pill_edge')) void refresh();
    });
    return () => { void unlisten.then((stop) => stop()); };
  });
</script>

<!-- Arrow keys go to the edge they point at, so the diagram works like it looks. -->
<div class="picker" class:unsupported={!supported} data-setting-target="appearance-pill-edge">
  <div bind:this={group} class="screen" role="radiogroup" aria-label="Pill position" tabindex="-1" {onkeydown}>
    <span class="window" aria-hidden="true"><i></i><b></b><b></b><b class="short"></b></span>
    {#key edge}<span class="mark {edge}" aria-hidden="true"><i></i><i></i><i></i><i></i><i></i></span>{/key}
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
    --inset: 8px;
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
  .spot:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .spot:not([aria-disabled='true']) { cursor: pointer; }

  .mark {
    position: absolute; display: flex; align-items: center; justify-content: center; gap: 2px;
    width: var(--mark-long); height: var(--mark-short);
    border: 1px solid var(--pill-line); border-radius: var(--r-full); background: var(--pill-bg);
    animation: mark-in var(--ui-duration-panel) var(--ui-ease-spring);
  }
  .mark.top { top: var(--inset); left: 50%; margin-left: -17px; --from: 0, -10px; }
  .mark.bottom { bottom: var(--inset); left: 50%; margin-left: -17px; --from: 0, 10px; }
  .mark.left, .mark.right { top: 50%; margin-top: -17px; flex-direction: column; width: var(--mark-short); height: var(--mark-long); }
  .mark.left { left: var(--inset); --from: -10px, 0; }
  .mark.right { right: var(--inset); --from: 10px, 0; }
  .mark i { width: 2px; height: 4px; border-radius: 1px; background: var(--pill-bar); }
  .mark i:nth-child(3) { height: 7px; } .mark i:nth-child(2), .mark i:nth-child(4) { height: 5px; }
  .mark.left i, .mark.right i { width: 4px; height: 2px; }
  .mark.left i:nth-child(3), .mark.right i:nth-child(3) { width: 7px; }
  @keyframes mark-in { from { transform: translate(var(--from)); opacity: 0; } }
  @media (prefers-reduced-motion: reduce) { .mark { animation: none; } }
</style>
