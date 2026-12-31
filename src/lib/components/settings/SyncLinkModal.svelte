<script lang="ts">
  import { SvelteSet } from 'svelte/reactivity';
  import { formatSyncError } from '../../errors';
  import { phone } from '../../phone/phone.svelte';
  import { refreshSyncStatus, syncStore } from '../../syncStore.svelte';
  import { invoke } from '../../tauri';
  import Dialog from '../Dialog.svelte';

  /** Closed without an answer. The request stays on the Sync page. */
  const later = new SvelteSet<string>();
  let busy = $state(false);
  let error = $state('');

  const asking = $derived((syncStore.status?.introductions ?? []).filter((device) => device.state === 'asks'));
  const device = $derived(asking.find((candidate) => !later.has(candidate.uuid)) ?? null);

  $effect(() => { for (const uuid of later) if (!asking.some((candidate) => candidate.uuid === uuid)) later.delete(uuid); });

  function close() {
    if (device) later.add(device.uuid);
    error = '';
  }

  async function answer(yes: boolean) {
    if (!device || busy) return;
    busy = true;
    error = '';
    try {
      await invoke(yes ? 'sync_link_through' : 'sync_decline_link', { deviceUuid: device.uuid });
      await refreshSyncStatus();
    } catch (err) {
      error = formatSyncError(err, 'Could not answer');
    } finally { busy = false; }
  }
</script>

{#if device}
  <Dialog title="Link with {device.name}?" description="{device.name} asks through {device.via || 'another device'}, which is paired with both." {busy} onclose={close}>
    <p class:error={!!error} role={error ? 'alert' : undefined}>
      {error || `Only link devices you own. Both will share your words, ${phone.on ? 'groups' : 'Contexts'}, and history.`}
    </p>
    {#snippet footer()}
      <button type="button" class="btn-ghost" disabled={busy} onclick={() => void answer(false)}>Don't link</button>
      <button type="button" class="btn-primary" disabled={busy} onclick={() => void answer(true)}>{busy ? 'Linking…' : 'Link'}</button>
    {/snippet}
  </Dialog>
{/if}

<style>
  p { color: var(--ink-mute); font-size: 13px; line-height: 1.5; margin: 0; overflow-wrap: anywhere; }
  p.error { color: var(--danger); }
</style>
