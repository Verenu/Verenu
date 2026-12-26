<script lang="ts">
  import type { Snippet } from 'svelte';
  import { isTopModal, modalFocusTrap } from '../modalFocus';
  import { portal } from '../portal';
  import { modalBackdrop, modalCard, MOTION_PX, motionPx } from '../motion';
  import Icon from './Icon.svelte';

  let {
    title,
    description = '',
    width = 440,
    busy = false,
    closable = true,
    layer = 70,
    class: className = '',
    id: givenId,
    initialFocus,
    restoreFocus,
    onclose,
    children,
    footer,
  }: {
    title: string;
    description?: string;
    width?: number;
    /** Blocks closing while something is being saved. */
    busy?: boolean;
    /** Show the close button in the corner. */
    closable?: boolean;
    /** Stacking order, for a dialog opened from another dialog. */
    layer?: number;
    class?: string;
    /** A fixed id, when something outside needs to find the dialog. The title gets `{id}-title`. */
    id?: string;
    initialFocus?: () => HTMLElement | null;
    restoreFocus?: () => HTMLElement | null;
    onclose: () => void;
    children?: Snippet;
    /** Buttons. Put the main action last. */
    footer?: Snippet;
  } = $props();

  const uid = $props.id();
  const id = $derived(givenId ?? uid);
  let card = $state<HTMLDivElement | null>(null);
  const close = () => { if (!busy) onclose(); };

  function onkeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || event.defaultPrevented || !isTopModal(card)) return;
    event.preventDefault();
    event.stopPropagation();
    close();
  }
</script>

<svelte:window {onkeydown} />

<button type="button" class="ui-modal-backdrop dialog-backdrop" aria-label="Close dialog" tabindex="-1" use:portal style:z-index={layer} onclick={close} transition:modalBackdrop={{ duration: 160 }}></button>
<div
  bind:this={card}
  class="ui-modal-card ui-modal-card--portalled dialog {className}"
  style:z-index={layer + 1}
  style:--ui-modal-w="{width}px"
  use:portal
  use:modalFocusTrap={{ active: true, initialFocus, restoreFocus }}
  role="dialog"
  aria-modal="true"
  aria-labelledby="{id}-title"
  aria-describedby={description ? `${id}-desc` : undefined}
  tabindex="-1"
  in:modalCard={{ duration: 200, distance: motionPx(MOTION_PX.nudge), scaleFrom: 0.98 }}
  out:modalCard={{ duration: 130, distance: motionPx(MOTION_PX.nudge) / 2, scaleFrom: 0.99 }}
>
  <div class="ui-modal-head dialog-head">
    <div>
      <h2 id="{id}-title" class="ui-modal-title modal-title">{title}</h2>
      {#if description}<p id="{id}-desc" class="ui-modal-copy dialog-desc">{description}</p>{/if}
    </div>
    {#if closable}<button type="button" class="icon-btn" aria-label="Close" disabled={busy} onclick={close}><Icon name="close" size={16} /></button>{/if}
  </div>
  {#if children}<div class="ui-modal-body dialog-body">{@render children()}</div>{/if}
  {#if footer}<div class="ui-modal-foot modal-footer"><div class="ui-modal-actions">{@render footer()}</div></div>{/if}
</div>

<style>
  .dialog-backdrop { border: 0; padding: 0; cursor: default; }
  .dialog { display: flex; flex-direction: column; outline: none; }
  .dialog-head { display: flex; align-items: flex-start; justify-content: space-between; gap: 16px; }
  .dialog-head .icon-btn { margin: -4px -6px 0 0; }
  .dialog-desc { margin-top: 4px; }
  .dialog-body { flex: 1 1 auto; min-height: 0; padding-top: 16px; padding-bottom: 20px; }
  .dialog-head + :global(.ui-modal-foot) { padding-top: 20px; }
</style>
