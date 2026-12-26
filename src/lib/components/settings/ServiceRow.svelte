<script lang="ts">
  import { onDestroy, type Snippet } from 'svelte';
  import { slide } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import { MOTION_MS, motionMs } from '../../motion';
  import Icon from '../Icon.svelte';

  export type Badge = { tone: 'ok' | 'warn' | 'bad' | 'plain'; text: string };

  /** One thing that can run dictation, with what it costs and where speech goes. Opens to show how to set it up. */
  let {
    name,
    cost,
    voice,
    badge = null,
    open = false,
    target,
    mark,
    action,
    ontoggle,
    children,
  }: {
    name: string;
    cost: string;
    voice: string;
    badge?: Badge | null;
    open?: boolean;
    target: string;
    mark: Snippet;
    /** The likely next step. A badge or an open row takes its place. */
    action?: { label: string; onclick: () => void } | null;
    ontoggle: () => void;
    children: Snippet;
  } = $props();

  const id = $props.id();
  let hit = $state<HTMLButtonElement | null>(null);
  let focusTimer: ReturnType<typeof setTimeout> | undefined;
  onDestroy(() => clearTimeout(focusTimer));

  /** A button that does its job often disappears. Put the keyboard back on the row instead of at the top of the window. */
  function keepFocus() {
    clearTimeout(focusTimer);
    focusTimer = setTimeout(() => {
      if (!document.activeElement || document.activeElement === document.body) hit?.focus({ preventScroll: true });
    }, 60);
  }
</script>

<li class="service" class:open data-setting-target={target}>
  <div class="head">
    <button bind:this={hit} type="button" class="hit" aria-expanded={open} aria-controls={open ? id : undefined} aria-label={`${name}. ${cost}. ${voice}.${badge ? ` ${badge.text}.` : ''}`} onclick={ontoggle}></button>
    <span class="mark" aria-hidden="true">{@render mark()}</span>
    <span class="name">{name}</span>
    <span class="cost">{cost}</span>
    <span class="voice">{voice}</span>
    <span class="state">
      {#if badge}<span class="ui-badge" class:ui-badge--ok={badge.tone === 'ok'} class:ui-badge--warn={badge.tone === 'warn'} class:ui-badge--bad={badge.tone === 'bad'}>{badge.text}</span>{/if}
      {#if action && !open && !badge}<button type="button" class="btn-ghost btn-compact action" aria-label={`${action.label} ${name}`} onclick={() => { action.onclick(); keepFocus(); }}>{action.label}</button>{/if}
    </span>
    <span class="chevron ui-chevron" class:open aria-hidden="true"><Icon name="chevronDown" size={14} /></span>
  </div>
  {#if open}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div {id} class="body" onclick={keepFocus} transition:slide={{ duration: motionMs(MOTION_MS.base), easing: cubicOut }}>{@render children()}</div>
  {/if}
</li>

<style>
  .service { position: relative; }
  .service + :global(.service)::before { content: ''; position: absolute; top: 0; left: var(--s-4); right: 0; height: 1px; background: var(--line-soft); }
  .head { position: relative; display: grid; grid-template-columns: 36px minmax(0, 0.8fr) minmax(0, 1.25fr) minmax(0, 0.95fr) 116px 14px; align-items: center; column-gap: 12px; min-height: 56px; padding: 8px 14px; pointer-events: none; }
  .hit { position: absolute; inset: 0; border: 0; background: transparent; cursor: pointer; pointer-events: auto; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  .hit:hover { background: var(--control-hover); }
  .hit:focus-visible { outline: 2px solid var(--focus); outline-offset: -3px; border-radius: var(--r-md); }
  .service:first-child .hit { border-radius: calc(var(--r-md) - 1px) calc(var(--r-md) - 1px) 0 0; }
  .head > span { position: relative; min-width: 0; }
  .mark { display: grid; place-items: center; }
  .name { color: var(--ink-strong); font-size: var(--fs-body); font-weight: 600; line-height: 1.35; overflow-wrap: anywhere; }
  .cost, .voice { color: var(--ink-soft); font-size: var(--fs-small); line-height: 1.4; }
  .voice { color: var(--ink-mute); }
  .state { display: flex; align-items: center; justify-content: flex-end; gap: 8px; }
  .action { pointer-events: auto; }
  .chevron { display: grid; color: var(--ink-mute); }
  .body { padding: 8px var(--s-4) var(--s-4) 62px; }

  @container settings-panel (max-width: 600px) {
    .head { grid-template-columns: 36px minmax(0, 1fr) auto 14px; row-gap: 1px; padding-block: 10px; }
    .name { grid-column: 2; }
    .cost { grid-column: 2; grid-row: 2; }
    .voice { grid-column: 2; grid-row: 3; }
    .mark { grid-row: 1 / span 3; align-self: start; }
    .state { grid-column: 3; grid-row: 1 / span 3; flex-direction: column; align-items: flex-end; }
    .chevron { grid-column: 4; grid-row: 1 / span 3; }
    .body { padding-left: var(--s-4); }
  }
</style>
