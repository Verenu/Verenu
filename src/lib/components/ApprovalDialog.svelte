<script lang="ts">
  import type { Snippet } from 'svelte';
  import { isTopModal, modalFocusTrap } from '../modalFocus';
  import { portal } from '../portal';
  import { modalBackdrop, modalCard, MOTION_PX, motionPx } from '../motion';

  /**
   * A security question: something outside Verenu asks for access.
   * Deny has the focus, and Escape and a click outside also deny. Everything the person needs to decide is on
   * screen: who asks, the code to compare, what it gets, and for how long. Never move any of it behind a disclosure.
   */
  let {
    title,
    asker,
    code,
    duration,
    role = 'dialog',
    width = 620,
    busy = false,
    error = '',
    denyLabel = 'Deny',
    ondeny,
    children,
    allow,
  }: {
    /** Names what asks, in full. Long names wrap. */
    title: string;
    /** Says that the request comes from outside Verenu. */
    asker: string;
    code: string;
    duration: string;
    role?: 'dialog' | 'alertdialog';
    width?: number;
    busy?: boolean;
    error?: string;
    /** For screen readers, on the area outside the dialog. */
    denyLabel?: string;
    ondeny: () => void;
    /** What it can and cannot do. */
    children: Snippet;
    /** The Allow buttons. They stay plain, so none of them looks like the default. */
    allow: Snippet;
  } = $props();

  const id = $props.id();
  let card = $state<HTMLDivElement | null>(null);
  let denyButton = $state<HTMLButtonElement | null>(null);

  function onkeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || !isTopModal(card)) return;
    event.preventDefault();
    if (!busy) ondeny();
  }
</script>

<svelte:window {onkeydown} />

<button type="button" class="ui-modal-backdrop backdrop" aria-label={denyLabel} tabindex="-1" use:portal disabled={busy} onclick={ondeny} in:modalBackdrop|global={{ duration: 180 }} out:modalBackdrop|global={{ duration: 160 }}></button>
<div
  bind:this={card}
  class="ui-modal-card ui-modal-card--portalled approval"
  style:--ui-modal-w="{width}px"
  use:portal
  use:modalFocusTrap={{ active: true, initialFocus: () => denyButton, restoreFocus: () => null }}
  {role}
  aria-modal="true"
  aria-labelledby="{id}-title"
  aria-describedby="{id}-asker {id}-code {id}-duration"
  tabindex="-1"
  in:modalCard|global={{ duration: 220, distance: motionPx(MOTION_PX.panel), scaleFrom: 0.97 }}
  out:modalCard|global={{ duration: 160, distance: motionPx(MOTION_PX.nudge), scaleFrom: 0.985 }}
>
  <div class="ui-modal-head">
    <h2 id="{id}-title" class="ui-modal-title title">{title}</h2>
    <p id="{id}-asker" class="ui-modal-copy asker">{asker}</p>
  </div>
  <div class="ui-modal-body scrollbar-standard">
    <div id="{id}-code" class="compare">
      <p>Allow it only if it shows this same code</p>
      <p class="code" aria-label={`Code ${[...code].join(' ')}`}>{code}</p>
    </div>
    <p id="{id}-duration" class="duration">{duration}</p>
    {@render children()}
  </div>
  <div class="ui-modal-foot">
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <div class="ui-modal-actions">
      <button bind:this={denyButton} type="button" class="btn-ghost deny" disabled={busy} onclick={ondeny}>Deny</button>
      {@render allow()}
    </div>
  </div>
</div>

<style>
  .backdrop { border: 0; cursor: default; padding: 0; z-index: 160; }
  .approval { display: flex; flex-direction: column; outline: none; z-index: 161; }
  .title { overflow-wrap: anywhere; }
  .asker { margin-top: 4px; }
  .ui-modal-body { flex: 1 1 auto; min-height: 0; padding-bottom: 12px; padding-top: 12px; }
  .compare { align-items: baseline; background: var(--paper-2); border-radius: var(--r-sm); display: flex; flex-wrap: wrap; gap: 0 16px; justify-content: space-between; padding: 10px 14px; }
  .compare p { color: var(--ink-soft); font-size: 13px; line-height: 1.5; margin: 0; }
  .compare .code { color: var(--ink-strong); font-family: var(--mono); font-size: 22px; font-weight: 600; letter-spacing: 0.08em; line-height: 1.35; overflow-wrap: anywhere; user-select: text; }
  .duration { color: var(--ink-soft); font-size: 13px; line-height: 1.5; margin: 10px 0 0; text-wrap: pretty; }
  .error { color: var(--danger); font-size: 13px; line-height: 1.5; margin: 0 0 10px; overflow-wrap: anywhere; }
  .ui-modal-foot { border-top: 1px solid var(--line-soft); padding-top: 14px; }
  @media (max-width: 480px) { .ui-modal-actions > :global(button) { flex: 1 1 auto; } }
  /* The browser hides the focus ring after a mouse click. Here it must show which button Enter presses. */
  .deny:focus { outline: 2px solid var(--focus); outline-offset: 2px; }
</style>
