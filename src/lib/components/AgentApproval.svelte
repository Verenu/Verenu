<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '../tauri';
  import { isBrowserDevSession } from '../devSession';
  import { startPolling } from '../polling';
  import { isDictationOnly, type AccessRequest } from '../appAccess';
  import AgentPairDialog from './AgentPairDialog.svelte';
  import AppPairDialog from './AppPairDialog.svelte';

  let request = $state<AccessRequest | null>(null);
  let busy = $state(false);
  let error = $state('');

  async function refresh() {
    if (isBrowserDevSession() || busy) return;
    let next: AccessRequest | null = null;
    try { next = await invoke<AccessRequest | null>('agent_pending_request'); }
    catch { /* No desktop backend, so nothing can be waiting. */ }
    if (busy) return;
    if (next?.id !== request?.id) error = '';
    // Close the old dialog first. The next check opens a fresh one, so a click
    // or a focused button meant for one request never answers another.
    request = request && next && next.id !== request.id ? null : next;
  }

  async function respond(approve: boolean, scopes: string[] = []) {
    if (!request || busy) return;
    busy = true;
    error = '';
    try {
      await invoke('agent_respond', { id: request.id, approve, scopes });
      request = null;
    } catch {
      error = 'Your choice was not saved. Try again, or start over from the app that asked.';
    } finally { busy = false; }
  }

  onMount(() => {
    // Verenu shows its window when a request arrives. Becoming visible checks
    // at once, because browsers slow down timers in a hidden window.
    const polling = startPolling(refresh, 1000, { hiddenIntervalMs: 1000 });
    window.addEventListener('focus', polling.request);
    return () => {
      window.removeEventListener('focus', polling.request);
      polling.stop();
    };
  });
</script>

{#if request?.client && isDictationOnly(request.client.scopes)}
  <AppPairDialog
    client={request.client}
    code={request.code}
    persistent={request.persistent}
    {busy}
    {error}
    ondeny={() => void respond(false)}
    onapprove={() => void respond(true, ['dictation'])}
  />
{:else if request}
  <AgentPairDialog
    client={request.client}
    code={request.code}
    persistent={request.persistent}
    {busy}
    {error}
    ondeny={() => void respond(false)}
    onapprove={(scopes) => void respond(true, scopes)}
  />
{/if}
