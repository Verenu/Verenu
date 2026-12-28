<script lang="ts">
  import { formatSyncError } from '../../errors';
  import { phone } from '../../phone/phone.svelte';
  import { refreshSyncStatus, syncStore } from '../../syncStore.svelte';
  import { invoke } from '../../tauri';
  import Dialog from '../Dialog.svelte';
  import PairCode from './sync/PairCode.svelte';

  let code = $state('');
  let busy = $state(false);
  let error = $state('');
  let activePeerUuid = $state('');
  let input = $state<HTMLInputElement | null>(null);

  const incoming = $derived(
    syncStore.status?.pairing?.kind === 'incoming' && syncStore.status.pairing.phase !== 'failed'
      ? syncStore.status.pairing
      : null,
  );
  const shownError = $derived(error || (incoming?.error ? formatSyncError(incoming.error, 'Could not complete pairing') : ''));

  $effect(() => {
    const peerUuid = incoming?.peer_uuid ?? '';
    if (peerUuid === activePeerUuid) return;
    activePeerUuid = peerUuid;
    code = '';
    error = '';
  });

  async function pair() {
    if (!incoming || busy || code.length !== 6) return;
    busy = true;
    error = '';
    try {
      await invoke('sync_respond_to_pairing', { code, approve: true });
      await refreshSyncStatus();
    } catch (err) {
      error = formatSyncError(err, 'Could not complete pairing');
    } finally { busy = false; }
    if (error) requestAnimationFrame(() => input?.focus());
  }

  async function reject() {
    if (busy) return;
    busy = true;
    await invoke('sync_respond_to_pairing', { code: '', approve: false }).catch(() => {});
    await refreshSyncStatus();
    busy = false;
  }
</script>

{#if incoming}
  <Dialog
    title="Pair with {incoming.peer_name}?"
    description="Type the code shown on {incoming.peer_name}."
    class="pair-card"
    {busy}
    closable={false}
    initialFocus={() => input}
    onclose={() => void reject()}
  >
    <PairCode id="pair-code-input" label="Code shown on {incoming.peer_name}" {code} disabled={busy} invalid={!!shownError} describedby="pair-code-note" bind:input oncode={(next) => { code = next; error = ''; }} onsubmit={() => void pair()} />
    <p class="note" class:error={!!shownError} id="pair-code-note" role={shownError ? 'alert' : undefined}>
      {shownError || `Only pair devices you own. Both will share your words, ${phone.on ? 'groups' : 'Contexts'}, and history.`}
    </p>
    {#snippet footer()}
      <button type="button" class="btn-ghost" onclick={() => void reject()} disabled={busy}>Reject</button>
      <button type="button" class="btn-primary" onclick={() => void pair()} disabled={busy || code.length !== 6}>{busy ? 'Pairing…' : 'Pair'}</button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .note { color: var(--ink-mute); font-size: 13px; line-height: 1.5; margin: 14px 0 0; overflow-wrap: anywhere; }
  .note.error { color: var(--danger); }
</style>
