<script lang="ts">
  import Dialog from '../Dialog.svelte';

  let {
    title,
    body,
    confirmLabel,
    busy = false,
    priority = false,
    oncancel,
    onconfirm,
    restoreFocus,
  }: {
    title: string;
    body: string;
    confirmLabel: string;
    busy?: boolean;
    /** Opened from another dialog, so it has to sit above it. */
    priority?: boolean;
    oncancel: () => void;
    onconfirm: () => void;
    restoreFocus: () => HTMLElement | null;
  } = $props();

  let cancelButton = $state<HTMLButtonElement | null>(null);
</script>

<Dialog {title} description={body} {busy} closable={false} width={420} layer={priority ? 110 : 70} initialFocus={() => cancelButton} {restoreFocus} onclose={oncancel}>
  {#snippet footer()}
    <button bind:this={cancelButton} type="button" class="btn-ghost" disabled={busy} onclick={oncancel}>Cancel</button>
    <button type="button" class="btn-danger" disabled={busy} onclick={onconfirm}>{confirmLabel}</button>
  {/snippet}
</Dialog>
