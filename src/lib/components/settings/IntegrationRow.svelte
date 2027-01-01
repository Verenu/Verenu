<script lang="ts" module>
  export type IntegrationState = { tone: 'ok' | 'warn' | 'bad' | 'busy' | 'off'; text: string; meta?: string[] };
  /** What is wrong, in a sentence, and the one thing to do about it. */
  export type IntegrationProblem = { text: string; action?: { label: string; disabled?: boolean; onclick: () => void } };
</script>

<script lang="ts">
  import type { Snippet } from 'svelte';
  import { unfold } from '../../motion';
  import Disclosure from '../Disclosure.svelte';
  import Swap from '../Swap.svelte';

  /** One thing Verenu works with: what it is for, whether it works, and the next step. Put it straight into a Group. */
  let {
    name,
    label,
    purpose,
    target,
    busy = false,
    status = null,
    problem = null,
    icon,
    action,
    menu,
    details,
    view = '',
    children,
  }: {
    name: string;
    label: string;
    purpose: string;
    target: string;
    busy?: boolean;
    status?: IntegrationState | null;
    problem?: IntegrationProblem | null;
    icon: Snippet;
    /** The main action: one button, or a Toggle. */
    action?: Snippet;
    menu?: Snippet;
    /** Facts most people never need. */
    details?: Snippet;
    /** Names what the lower part shows, such as "form". When it changes, the part swaps in place. */
    view?: string;
    /** A form or a list that belongs to this integration. */
    children?: Snippet;
  } = $props();

  const id = $props.id();
</script>

<section class="integration" aria-label={label} aria-busy={busy} data-setting-target={target}>
  <div class="head">
    <div class="mark" aria-hidden="true">{@render icon()}</div>
    <div class="main">
      <h3>{name}</h3>
      <p class="purpose">{purpose}</p>
      {#if status}
        <div class="status">
          <span class="now" data-tone={status.tone}><i class="ui-dot" class:ui-dot--ok={status.tone === 'ok'} class:ui-dot--warn={status.tone === 'warn'} class:ui-dot--bad={status.tone === 'bad'} class:ui-dot--voice={status.tone === 'busy'} aria-hidden="true"></i><span>{status.text}</span></span>
          {#each status.meta ?? [] as fact (fact)}<span>{fact}</span>{/each}
        </div>
      {/if}
    </div>
    {#if action}<div class="action">{@render action()}</div>{/if}
    {#if menu}<div class="menu">{@render menu()}</div>{/if}
  </div>

  {#if problem}
    <div class="body problem" role="status" transition:unfold>
      <p>{problem.text}</p>
      {#if problem.action}<button type="button" class="btn-ghost btn-compact" disabled={problem.action.disabled} onclick={problem.action.onclick}>{problem.action.label}</button>{/if}
    </div>
  {/if}
  <Swap {view}>
    {#if children}<div class="body">{@render children()}</div>{/if}
    {#if details}<div class="body details"><Disclosure label="Details" id="{id}-details">{@render details()}</Disclosure></div>{/if}
  </Swap>
</section>

<style>
  .integration { min-width: 0; padding: 14px var(--s-4); position: relative; }
  .integration + :global(.integration)::before { background: var(--line-soft); content: ''; height: 1px; left: var(--s-4); position: absolute; right: 0; top: 0; }
  .head { align-items: start; column-gap: 14px; display: grid; grid-template-areas: 'mark main action menu'; grid-template-columns: 40px minmax(0, 1fr) auto auto; }
  .head:not(:has(.menu)) { grid-template-areas: 'mark main action'; grid-template-columns: 40px minmax(0, 1fr) auto; }
  .mark { align-items: center; background: var(--paper-2); border-radius: var(--r-sm); color: var(--ink-soft); display: flex; grid-area: mark; height: 40px; justify-content: center; width: 40px; }
  .mark :global(img) { height: 24px; width: 24px; }
  .main { grid-area: main; min-width: 0; }
  h3 { color: var(--ink-strong); font-size: var(--fs-body); font-weight: 600; line-height: 1.4; margin: 0; overflow-wrap: anywhere; }
  .purpose { color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.5; margin: 0; text-wrap: pretty; }
  .status { color: var(--ink-mute); display: flex; flex-wrap: wrap; font-size: var(--fs-small); gap: 0 12px; line-height: 1.5; margin-top: 4px; }
  .status > span { min-width: 0; overflow-wrap: anywhere; }
  .now { align-items: baseline; color: var(--ink-strong); display: inline-flex; gap: 7px; }
  .now .ui-dot { transform: translateY(-1px); }
  .now[data-tone='warn'] { color: var(--warning); }
  .now[data-tone='bad'] { color: var(--danger); }
  .now[data-tone='off'], .now[data-tone='busy'] { color: var(--ink-soft); }
  .action { align-items: center; display: flex; gap: 8px; grid-area: action; min-height: 40px; }
  .menu { align-items: center; display: flex; grid-area: menu; margin: 0 -6px 0 -6px; min-height: 40px; }
  .body { margin-left: 54px; min-width: 0; }
  .problem p { color: var(--ink-soft); font-size: 13px; line-height: 1.5; margin: 0; max-width: 60ch; overflow-wrap: anywhere; padding-top: 8px; text-wrap: pretty; }
  .problem button { margin-top: 10px; }
  .details { margin-top: 6px; }

  .integration :global(.int-form) { padding: 14px 0 4px; }
  .integration :global(.int-form label) { color: var(--ink-strong); display: block; font-size: 13px; font-weight: 500; margin: 0 0 6px; }
  .integration :global(.int-row) { align-items: stretch; display: flex; flex-wrap: wrap; gap: 8px; }
  .integration :global(.int-row .ui-input) { flex: 1 1 200px; min-width: 0; }
  /* A phone form has a Cancel: it sits beside the field, and the main button takes the row below. */
  :global(:root[data-phone]) .integration :global(.int-row:has(> .btn-ghost) .ui-input) { flex-basis: 0; }
  :global(:root[data-phone]) .integration :global(.int-row > .btn-ghost ~ .btn-primary) { flex-basis: 100%; }
  .integration :global(.int-help) { color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.5; margin: 8px 0 0; max-width: 62ch; text-wrap: pretty; }
  .integration :global(.int-error) { color: var(--danger); font-size: var(--fs-small); line-height: 1.5; margin: 8px 0 0; overflow-wrap: anywhere; }
  .integration :global(.int-facts) { display: grid; font-size: var(--fs-small); gap: 4px 16px; grid-template-columns: max-content minmax(0, 1fr); line-height: 1.5; margin: 4px 0 2px; }
  .integration :global(.int-facts.example) { grid-template-columns: 56px minmax(0, 1fr); margin: 8px 0 0; }
  .integration :global(.int-facts dt) { color: var(--ink-mute); }
  .integration :global(.int-facts dd) { color: var(--ink-soft); margin: 0; overflow-wrap: anywhere; }

  @container settings-panel (max-width: 440px) {
    .head:has(.menu) { grid-template-areas: 'mark main menu' '. action action'; grid-template-columns: 40px minmax(0, 1fr) auto; }
    .head:not(:has(.menu)) { grid-template-areas: 'mark main' '. action'; grid-template-columns: 40px minmax(0, 1fr); }
    .action { min-height: 0; padding-top: 8px; }
    .menu :global(.icon-btn) { height: 44px; width: 44px; }
    .menu { margin-right: -10px; }
    .body:has(:global(.int-form)) { margin-left: 0; }
    .details :global(.disclosure-trigger) { min-height: 44px; }
    .integration :global(.int-facts) { gap: 0; grid-template-columns: minmax(0, 1fr); }
    .integration :global(.int-facts dd) { margin-bottom: 6px; }
  }
</style>
