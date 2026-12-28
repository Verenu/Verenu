<script lang="ts">
  import { onDestroy, type Snippet } from 'svelte';
  import { unfold } from '../../motion';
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
    /** The likely next step. An open row takes its place, and so does a badge unless the step goes `beside` it. */
    action?: { label: string; onclick: () => void; beside?: boolean } | null;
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
    <span class="state" class:both={!!badge && action?.beside && !open}>
      {#if badge}<span class="ui-badge" class:ui-badge--ok={badge.tone === 'ok'} class:ui-badge--warn={badge.tone === 'warn'} class:ui-badge--bad={badge.tone === 'bad'}>{badge.text}</span>{/if}
      {#if action && !open && (!badge || action.beside)}<button type="button" class="btn-ghost btn-compact action" aria-label={`${action.label} ${name}`} onclick={() => { action.onclick(); keepFocus(); }}>{action.label}</button>{/if}
    </span>
    <span class="chevron ui-chevron" class:open aria-hidden="true"><Icon name="chevronDown" size={14} /></span>
  </div>
  {#if open}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div {id} class="body" onclick={keepFocus} transition:unfold>{@render children()}</div>
  {/if}
</li>

<style>
  .service { position: relative; }
  .service + :global(.service)::before { content: ''; position: absolute; top: 0; left: var(--s-4); right: 0; height: 1px; background: var(--line-soft); }
  .head { position: relative; display: grid; grid-template-columns: 36px minmax(0, 1fr) auto 14px; align-items: center; gap: 1px 12px; min-height: 56px; padding: 9px var(--s-4); pointer-events: none; }
  .hit { position: absolute; inset: 0; border: 0; background: transparent; cursor: pointer; pointer-events: auto; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  .hit:hover { background: var(--control-hover); }
  .hit:focus-visible { outline: 2px solid var(--focus); outline-offset: -3px; border-radius: var(--r-md); }
  .service:first-child .hit { border-radius: calc(var(--r-md) - 1px) calc(var(--r-md) - 1px) 0 0; }
  .service:first-child .hit:focus-visible { border-radius: calc(var(--r-md) - 1px); }
  .head > span { position: relative; min-width: 0; }
  .mark { display: grid; grid-row: 1 / span 2; place-items: center; }
  .name { grid-column: 2; color: var(--ink-strong); font-size: var(--fs-body); font-weight: 600; line-height: 1.35; overflow-wrap: anywhere; }
  .cost { grid-column: 2; grid-row: 2; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.4; }
  .state { display: flex; grid-column: 3; grid-row: 1 / span 2; align-items: center; justify-content: flex-end; gap: 8px; }
  .action { pointer-events: auto; }
  .chevron { display: grid; grid-column: 4; grid-row: 1 / span 2; color: var(--ink-mute); }
  .body { padding: 8px var(--s-4) var(--s-4) 64px; }

  @container settings-panel (max-width: 600px) {
    .head { padding-block: 10px; }
    .mark { align-self: start; }
    .state:not(.both) { flex-direction: column; align-items: flex-end; }
    .body { padding-left: var(--s-4); }
  }
</style>
