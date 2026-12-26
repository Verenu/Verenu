<script lang="ts">
  import Dialog from '../Dialog.svelte';

  /** A yes or no question before a setting changes something that is hard to undo. */
  let {
    title,
    body,
    confirmLabel,
    danger = false,
    id,
    oncancel,
    onconfirm,
    restoreFocus,
  }: {
    title: string;
    body: string;
    confirmLabel: string;
    danger?: boolean;
    id?: string;
    oncancel: () => void;
    onconfirm: () => void;
    restoreFocus?: () => HTMLElement | null;
  } = $props();

  let cancelButton = $state<HTMLButtonElement | null>(null);
</script>

<Dialog {id} class="modal-card" {title} description={body} width={420} closable={false} initialFocus={() => cancelButton} {restoreFocus} onclose={oncancel}>
  {#snippet footer()}
    <button bind:this={cancelButton} type="button" class="btn-ghost" onclick={oncancel}>Cancel</button>
    <button type="button" class={danger ? 'btn-danger' : 'btn-primary'} onclick={onconfirm}>{confirmLabel}</button>
  {/snippet}
</Dialog>
