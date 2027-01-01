<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke, listen } from '../../tauri';
  import { createListenerScope } from '../../listenerScope';
  import { formatIpcError } from '../../errors';
  import { KIND_LABELS, expiryText, lastUsedText, permissionText, type AccessGrant } from '../../appAccess';
  import { phone } from '../../phone/phone.svelte';
  import Callout from '../Callout.svelte';
  import Icon from '../Icon.svelte';
  import IntegrationConfirmDialog from './IntegrationConfirmDialog.svelte';

  /** The list as it is now, or null while nobody knows it. */
  let { known = $bindable(null) }: { known?: AccessGrant[] | null } = $props();

  let grants = $state<AccessGrant[] | null>(null);
  let loadError = $state('');
  let removing = $state<AccessGrant | null>(null);
  let busy = $state(false);
  let removeError = $state('');
  let now = $state(Date.now());
  let list = $state<HTMLElement | null>(null);
  let latest = 0;
  $effect(() => { known = loadError ? null : grants; });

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

<div class="access" bind:this={list} tabindex="-1">
  {#if loadError}
    <div class="notice"><Callout severity="error" action={{ label: 'Try again', onclick: () => void load() }}>{loadError}</Callout></div>
  {/if}
  {#if removeError}<div class="notice"><Callout severity="error" onDismiss={() => (removeError = '')}>{removeError}</Callout></div>{/if}
  {#if grants?.length}
    <ul>
      {#each grants as grant (grant.id)}
        <li data-access-id={grant.id}>
          <div class="info">
            <h3>{grant.name}{#if grant.recording} <span class="recording" role="status">Recording now</span>{/if}</h3>
            <p>{permissionText(grant.scopes)}</p>
            <p class="meta">{[KIND_LABELS[grant.kind] ?? grant.kind, lastUsedText(grant.last_used_at, now), expiryText(grant)].filter(Boolean).join(' · ')}</p>
          </div>
          <button type="button" class="btn-ghost btn-compact" aria-label={`Remove access for ${grant.name}`} onclick={() => (removing = grant)}>Remove</button>
        </li>
      {/each}
    </ul>
  {:else if grants}
    <div class="empty">
      <p>No apps have access. An app appears here after it asks and you allow it.</p>
      {#if !phone.on}
      <ul class="how">
        <li><Icon name="message" size={15} />The app asks first, and you see what it wants to do.</li>
        <li><Icon name="mic" size={15} />The pill shows whenever an app is recording.</li>
        <li><Icon name="lock" size={15} />You can take access back here at any time.</li>
      </ul>
      {/if}
    </div>
  {:else if !loadError}
    <p class="empty" role="status">Loading…</p>
  {/if}
</div>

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
  .access { outline: none; }
  .notice { padding: 14px var(--s-4); }
  ul { list-style: none; margin: 0; padding: 0; }
  li { align-items: flex-start; display: flex; gap: 14px; justify-content: space-between; padding: 14px var(--s-4); position: relative; }
  li + li::before, .access + :global(.integration)::before { background: var(--line-soft); content: ''; height: 1px; left: var(--s-4); position: absolute; right: 0; top: 0; }
  .info { min-width: 0; overflow-wrap: anywhere; }
  h3 { color: var(--ink-strong); font-size: var(--fs-body); font-weight: 600; line-height: 1.4; margin: 0; }
  p { color: var(--ink-soft); font-size: var(--fs-small); line-height: 1.5; margin: 0; text-wrap: pretty; }
  .meta, .empty { color: var(--ink-mute); }
  .empty { padding: 14px var(--s-4); }
  .empty p { color: var(--ink-soft); }
  .how { display: grid; gap: 6px; margin-top: 10px; }
  .how li { align-items: center; color: var(--ink-mute); font-size: var(--fs-small); gap: 10px; justify-content: flex-start; line-height: 1.5; padding: 0; }
  .how li::before { content: none; }
  .how :global(svg) { flex: 0 0 auto; color: var(--ink-faint); }
  .recording { color: var(--danger); font-size: var(--fs-small); margin-left: 6px; }
  li button { flex: 0 0 auto; }
</style>
