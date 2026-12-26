<script lang="ts">
  import { modalFocusTrap } from '../../modalFocus';
  import { modalBackdrop, modalCard, MOTION_PX, motionPx } from '../../motion';

  let {
    title,
    body,
    confirmLabel,
    danger = false,
    oncancel,
    onconfirm,
    restoreFocus,
  }: {
    title: string;
    body: string;
    confirmLabel: string;
    danger?: boolean;
    oncancel: () => void;
    onconfirm: () => void;
    restoreFocus?: () => HTMLElement | null;
  } = $props();

  const id = `confirm-${Math.random().toString(36).slice(2, 9)}`;
  let cancelButton = $state<HTMLButtonElement | null>(null);

  function onWindowKeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || event.defaultPrevented) return;
    event.preventDefault();
    oncancel();
  }
</script>

<svelte:window onkeydown={onWindowKeydown} />

<button type="button" class="ui-modal-backdrop confirm-backdrop" aria-label="Close dialog" tabindex="-1" onclick={oncancel} in:modalBackdrop={{ duration: 180 }} out:modalBackdrop={{ duration: 160 }}></button>
<div
  class="ui-modal-card modal-card"
  use:modalFocusTrap={{ active: true, initialFocus: () => cancelButton, restoreFocus }}
  role="dialog"
  aria-modal="true"
  aria-labelledby={`${id}-title`}
  aria-describedby={`${id}-body`}
  tabindex="-1"
  in:modalCard={{ duration: 220, distance: motionPx(MOTION_PX.panel), scaleFrom: 0.97 }}
  out:modalCard={{ duration: 160, distance: motionPx(MOTION_PX.nudge), scaleFrom: 0.985 }}
>
  <div class="ui-modal-head"><h2 id={`${id}-title`} class="ui-modal-title">{title}</h2></div>
  <div class="ui-modal-body"><p id={`${id}-body`} class="ui-modal-copy">{body}</p></div>
  <div class="ui-modal-foot">
    <div class="ui-modal-actions">
      <button bind:this={cancelButton} type="button" class="btn-ghost" onclick={oncancel}>Cancel</button>
      <button type="button" class={danger ? 'btn-danger' : 'btn-primary'} onclick={onconfirm}>{confirmLabel}</button>
    </div>
  </div>
</div>

<style>
  .confirm-backdrop { border: 0; padding: 0; appearance: none; cursor: default; }
</style>
