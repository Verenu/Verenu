<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke, listen } from '../../tauri';
  import { createListenerScope } from '../../listenerScope';
  import { formatIpcError } from '../../errors';
  import { KIND_LABELS, expiryText, lastUsedText, permissionText, type AccessGrant } from '../../appAccess';
  import Callout from '../Callout.svelte';
  import IntegrationConfirmDialog from './IntegrationConfirmDialog.svelte';

  let grants = $state<AccessGrant[] | null>(null);
  let loadError = $state('');
  let removing = $state<AccessGrant | null>(null);
  let busy = $state(false);
  let removeError = $state('');
  let now = $state(Date.now());
  let list = $state<HTMLElement | null>(null);
  let latest = 0;

  async function load() {
    const request = ++latest;
    try {
      const result = await invoke<AccessGrant[]>('access_list');
      if (request !== latest) return;
      grants = result ?? [];
      loadError = '';
      now = Date.now();
    } catch (err) {
      if (request === latest) loadError = formatIpcError(err, 'Verenu could not load the apps that have access.');
    }
  }

  async function remove() {
    if (!removing || busy) return;
    busy = true;
    removeError = '';
    const { id, name } = removing;
    try {
      await invoke('access_revoke', { id });
      grants = grants?.filter((grant) => grant.id !== id) ?? null;
    } catch {
      removeError = `${name} is stopped for now, but gets its access back when Verenu restarts because removing it failed. Try again.`;
    }
    busy = false;
    removing = null;
    void load();
  }

  onMount(() => {
    const scope = createListenerScope();
    for (const event of ['verenu:access-changed', 'verenu:app-dictation']) {
      scope.track(listen(event, () => void load())).catch(() => {});
    }
    void load();
    const timer = setInterval(() => (now = Date.now()), 30_000);
    return () => { scope.dispose(); clearInterval(timer); };
  });
</script>

<section aria-labelledby="app-access-title" data-setting-target="app-access" bind:this={list} tabindex="-1">
  <h3 id="app-access-title" class="settings-subhead">Apps that can use dictation</h3>
  {#if loadError}
    <Callout severity="error" action={{ label: 'Try again', onclick: () => void load() }}>{loadError}</Callout>
  {/if}
  {#if removeError}<Callout severity="error" onDismiss={() => (removeError = '')}>{removeError}</Callout>{/if}
  {#if grants?.length}
    <ul>
      {#each grants as grant (grant.id)}
        <li data-access-id={grant.id}>
          <div class="info">
            <div class="name">{grant.name}</div>
            {#if grant.recording}<div class="recording" role="status">Recording now</div>{/if}
            <p>{permissionText(grant.scopes)}</p>
            <div class="meta">{[KIND_LABELS[grant.kind] ?? grant.kind, lastUsedText(grant.last_used_at, now), expiryText(grant)].filter(Boolean).join(' · ')}</div>
          </div>
          <button type="button" class="btn-ghost btn-compact" aria-label={`Remove access for ${grant.name}`} onclick={() => (removing = grant)}>Remove access</button>
        </li>
      {/each}
    </ul>
  {:else if grants}
    <p class="empty">No apps have access. An app appears here after it asks and you allow it.</p>
  {:else if !loadError}
    <p class="empty" role="status">Loading…</p>
  {/if}
</section>

{#if removing}
  <IntegrationConfirmDialog
    title={`Remove access for ${removing.name}?`}
    body={`${removing.name} can no longer use Verenu${removing.recording ? ', and its recording is cancelled now' : ''}. It must ask you again to get access back.`}
    confirmLabel={busy ? 'Removing…' : 'Remove access'}
    {busy}
    oncancel={() => (removing = null)}
    onconfirm={() => void remove()}
    restoreFocus={() => list}
  />
{/if}

<style>
  ul { display: grid; gap: 14px; list-style: none; margin: 0; padding: 0; }
  li { align-items: flex-start; display: flex; gap: 14px; }
  .info { color: var(--ink-soft); flex: 1; font-size: 12.5px; line-height: 1.5; min-width: 0; overflow-wrap: anywhere; }
  .info p { margin: 0; }
  .name { color: var(--ink-strong); font-size: 14px; font-weight: 600; }
  .recording { color: var(--danger); font-weight: 600; }
  .empty { color: var(--ink-mute); font-size: 12.5px; margin: 0; }
  li button { flex: 0 0 auto; }
</style>
