<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke, listen } from '../tauri';
  import { isBrowserDevSession } from '../devSession';
  import { startPolling } from '../polling';
  import { isDictationOnly, type AccessRequest } from '../appAccess';
  import AgentPairDialog from './AgentPairDialog.svelte';
  import AppPairDialog from './AppPairDialog.svelte';

  const ALLOW_DELAY_MS = 1000;
  type ShownRequest = AccessRequest & { opened: number };

  let shown = $state.raw<ShownRequest | null>(null);
  let opened = 0;
  let allowReady = $state(false);
  let allowTimer: ReturnType<typeof setTimeout> | undefined;
  let busy = $state(false);
  let polling: ReturnType<typeof startPolling> | undefined;
  let error = $state('');

  async function refresh() {
    if (isBrowserDevSession() || busy) return;
    let next: AccessRequest | null = null;
    try { next = await invoke<AccessRequest | null>('agent_pending_request'); }
    catch { }
    if (busy) return;
    if (shown) {
      if (!next || !sameRequest(shown, next)) {
        close();
        if (next && document.hidden) polling?.request();
      }
    } else if (next) {
      shown = { ...next, opened: ++opened };
      delayAllow();
    }
  }

  function sameRequest({ opened: _, ...current }: ShownRequest, next: AccessRequest) {
    return JSON.stringify(current) === JSON.stringify(next);
  }

  function close() {
    shown = null;
    error = '';
    allowReady = false;
    clearTimeout(allowTimer);
  }

  function delayAllow() {
    allowReady = false;
    clearTimeout(allowTimer);
    allowTimer = setTimeout(() => { allowReady = true; }, ALLOW_DELAY_MS);
  }

  function onWindowFocus() {
    if (shown) delayAllow();
    polling?.request();
  }

  async function respond(answered: ShownRequest, approve: boolean, scopes: string[] = []) {
    if (busy || answered.opened !== shown?.opened || (approve && !allowReady)) return;
    busy = true;
    error = '';
    try {
      await invoke('agent_respond', { id: answered.id, approve, scopes });
      close();
    } catch {
      error = 'Your choice was not saved. Try again, or start over from the app that asked.';
    } finally { busy = false; }
  }

  onMount(() => {
    const poll = polling = startPolling(refresh, 1000);
    const unlisten = listen('verenu:agent-request', poll.request);
    void unlisten.then(poll.request, () => {});
    window.addEventListener('focus', onWindowFocus);
    return () => {
      window.removeEventListener('focus', onWindowFocus);
      poll.stop();
      void unlisten.then((stop) => stop(), () => {});
      clearTimeout(allowTimer);
    };
  });
</script>

{#each shown ? [shown] : [] as request (request.opened)}
  {#if request.client && isDictationOnly(request.client.scopes)}
    <AppPairDialog
      client={request.client}
      code={request.code}
      persistent={request.persistent}
      {allowReady}
      {busy}
      {error}
      ondeny={() => void respond(request, false)}
      onapprove={() => void respond(request, true, ['dictation'])}
    />
  {:else}
    <AgentPairDialog
      client={request.client}
      code={request.code}
      persistent={request.persistent}
      {allowReady}
      {busy}
      {error}
      ondeny={() => void respond(request, false)}
      onapprove={(scopes) => void respond(request, true, scopes)}
    />
  {/if}
{/each}
