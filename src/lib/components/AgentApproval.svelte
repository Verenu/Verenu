<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke, isTauriRuntime, listen } from '../tauri';
  import { startPolling } from '../polling';
  import AgentPairDialog from './AgentPairDialog.svelte';

  let request = $state<{ code: string; id: string; persistent: boolean } | null>(null);
  let busy = $state(false);

  async function refresh() {
    if (!isTauriRuntime() || busy) return;
    try { request = await invoke<{ code: string; id: string; persistent: boolean } | null>('agent_pending_request'); }
    catch { request = null; }
  }

  async function respond(approve: boolean, scopes: string[] = []) {
    if (!request || busy) return;
    busy = true;
    try { await invoke('agent_respond', { id: request.id, approve, scopes }); }
    finally { request = null; busy = false; }
  }

  onMount(() => {
    // The backend announces each request, so a hidden window needs no timer.
    // Becoming visible also refreshes, in case the announcement was missed.
    const poll = startPolling(refresh, 1000);
    const unlisten = listen('verenu:agent-request', poll.request);
    void unlisten.then(poll.request, () => {});
    return () => {
      poll.stop();
      void unlisten.then((stop) => stop(), () => {});
    };
  });
</script>

{#if request}
  <AgentPairDialog
    code={request.code}
    persistent={request.persistent}
    {busy}
    ondeny={() => void respond(false)}
    onapprove={(scopes) => void respond(true, scopes)}
  />
{/if}
