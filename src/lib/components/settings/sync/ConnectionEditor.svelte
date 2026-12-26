<script lang="ts">
  import { untrack } from 'svelte';
  import { formatSyncError } from '../../../errors';
  import { invoke } from '../../../tauri';
  import type { PairedDevice } from '../../../syncStore.svelte';

  let { device, onclose, onsaved }: { device: PairedDevice; onclose: () => void; onsaved: () => void } = $props();

  let address = $state(untrack(() => device.connection_address ?? ''));
  let busy = $state(false);
  let error = $state('');
  let form = $state<HTMLFormElement | null>(null);
  const id = $props.id();

  function focus(node: HTMLInputElement) { node.focus(); node.select(); }

  function onkeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || !(event.target instanceof Node) || !form?.contains(event.target)) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    onclose();
  }

  async function save(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = '';
    try {
      await invoke('sync_set_peer_address', { deviceUuid: device.uuid, address });
      onsaved();
    } catch (err) {
      error = formatSyncError(err, 'Could not save this address');
    } finally {
      busy = false;
    }
  }
</script>

<svelte:window onkeydowncapture={onkeydown} />

<form class="editor" bind:this={form} onsubmit={save}>
  <label for={id}>Tailscale address of {device.name}</label>
  <div class="field">
    <input {id} class="ui-input" bind:value={address} placeholder="Connection details or 100.x.x.x:port" spellcheck="false" autocomplete="off" autocapitalize="none" disabled={busy} aria-describedby="{id}-help" use:focus />
    <div class="buttons">
      <button type="button" class="btn-ghost" disabled={busy} onclick={onclose}>Cancel</button>
      <button type="submit" class="btn-primary" disabled={busy}>{busy ? 'Saving…' : 'Save'}</button>
    </div>
  </div>
  {#if error}<p class="error" role="alert">{error}</p>{:else}<p id="{id}-help">Leave it empty to use only the local network.</p>{/if}
</form>

<style>
  .editor { padding: 12px 0 6px; }
  label { color: var(--ink-soft); display: block; font-size: var(--fs-small); font-weight: 500; margin-bottom: 6px; overflow-wrap: anywhere; }
  .field { display: flex; flex-wrap: wrap; gap: 8px; }
  .field input { flex: 1 1 200px; min-width: 0; }
  .buttons { display: flex; gap: 8px; }
  p { color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; margin: 6px 0 0; }
  p.error { color: var(--danger); }
</style>
