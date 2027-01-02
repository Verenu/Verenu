<script lang="ts">
  import { onMount } from 'svelte';
  import { formatIpcError } from '../errors';
  import { githubState, loadGithubSignIn } from '../githubStore.svelte';
  import { openExternal } from '../openExternal';
  import { formatLocal } from '../localTime.svelte';
  import Dialog from '../components/Dialog.svelte';
  import Disclosure from '../components/Disclosure.svelte';
  import LegalLinks from './LegalLinks.svelte';
  import { CONSENT_STATUS_LABEL, getInstallId } from './consent';
  import { acceptConsent, consentStore, loadConsent, requestDataDeletion } from './consentStore.svelte';

  /** Settings places the status and the delete action in different groups; onboarding and tests use both. */
  let { show = 'all', heading = 'Terms and data', first = true }: { show?: 'all' | 'terms' | 'install' | 'delete'; heading?: string; first?: boolean } = $props();

  let installId = $state('');
  let installIdError = $state('');
  let copied = $state(false);
  let copyError = $state(false);
  let confirmOpen = $state(false);
  let cancelButton = $state<HTMLButtonElement | null>(null);
  let deleteButton = $state<HTMLButtonElement | null>(null);
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;

  const status = $derived(consentStore.state?.status ?? null);
  const pending = $derived(status === 'deletion_pending');
  const canAccept = $derived(status === 'skipped' || status === 'unanswered' || status === 'update_required');
  const acceptedOn = $derived(
    consentStore.state?.acceptedAt
      ? formatLocal(new Date(consentStore.state.acceptedAt), { year: 'numeric', month: 'short', day: 'numeric' })
      : null,
  );

  onMount(() => {
    void loadConsent();
    getInstallId().then(
      (id) => (installId = id),
      (err) => (installIdError = formatIpcError(err)),
    );
    return () => clearTimeout(copiedTimer);
  });

  async function copyInstallId() {
    copyError = false;
    try {
      await navigator.clipboard.writeText(installId);
      copied = true;
      clearTimeout(copiedTimer);
      copiedTimer = setTimeout(() => (copied = false), 1800);
    } catch {
      copied = false;
      copyError = true;
    }
  }

  function askDelete() {
    consentStore.githubLoginLeft = false;
    confirmOpen = true;
  }

  async function confirmDelete() {
    const ok = await requestDataDeletion(consentStore.githubLoginLeft);
    if (ok) confirmOpen = false;
    else if (consentStore.githubLoginLeft) void loadGithubSignIn();
  }
</script>

{#if show === 'all' || show === 'terms'}
<h3 class="settings-subhead" class:first>{heading}</h3>

<div class="setting-row" data-setting-target="privacy-consent-status">
  <div>
    <div class="label">Terms and privacy</div>
    <div class="desc">
      <span data-testid="consent-status" title={status === 'accepted' && acceptedOn ? `Accepted on ${acceptedOn}` : undefined}>{status ? CONSENT_STATUS_LABEL[status] : 'Loading…'}</span>{#if status === 'accepted' && consentStore.state?.syncPending}, will sync when you are online{/if}{#if status === 'skipped'}. Analytics and Verenu service checks are off until you accept.{/if}
    </div>
    {#if consentStore.notice}<div class="desc consent-error" role="alert" data-testid="consent-notice">{consentStore.notice}</div>{/if}
    {#if consentStore.error}<div class="desc consent-error" role="alert">{consentStore.error}</div>{/if}
  </div>
  <div class="consent-actions">
    <LegalLinks compact />
    {#if canAccept}<button class="btn-primary" onclick={acceptConsent} disabled={consentStore.busy}>Accept terms</button>{/if}
  </div>
</div>
{/if}

{#if show === 'all' || show === 'install'}
<div class="setting-row" data-setting-target="privacy-install-id">
  <div>
    <div class="label">Install ID</div>
    <div class="desc">Support may ask for this.</div>
    {#if installIdError}<div class="desc consent-error" role="alert">{installIdError}</div>{/if}
    <code class="install-id" data-testid="install-id">{installId || '…'}</code>
    {#if copyError}<div class="desc consent-error" role="alert">Could not copy. Select the ID and copy it manually.</div>{/if}
  </div>
  <button class="btn-ghost" onclick={copyInstallId} disabled={!installId}>
    <span aria-live="polite">{copied ? 'Copied' : 'Copy'}</span>
  </button>
</div>
{/if}

{#if show === 'all' || show === 'delete'}
<div class="setting-row" data-setting-target="privacy-delete-data">
  <div>
    <div class="label">Delete my data</div>
    <div class="desc">
      {#if pending}
        <span data-testid="deletion-pending">Deletion pending.</span> Local data on this device is being removed, and Verenu is waiting for the server to confirm it deleted your record. This stays here until the server confirms.
      {:else}
        History, settings, words, API keys, and GitHub login. This cannot be undone.
      {/if}
    </div>
  </div>
  <button
    bind:this={deleteButton}
    class="btn-danger"
    onclick={askDelete}
    disabled={pending || consentStore.busy}
  >{pending ? 'Deletion pending' : 'Delete my data'}</button>
</div>
{/if}

{#if confirmOpen}
  <Dialog
    title="Delete your data?"
    busy={consentStore.busy}
    initialFocus={() => cancelButton}
    restoreFocus={() => deleteButton}
    onclose={() => (confirmOpen = false)}
  >
    <p class="ui-modal-copy">
      Deletes your history, settings, words, API keys, and GitHub login on this device. This cannot be undone. Verenu restarts when it is done.
    </p>
    <Disclosure label="What happens to analytics" id="delete-analytics">
      <p class="ui-modal-copy">
        Verenu also deletes the record it holds for this install, including your accepted terms, and the random analytics ID on this device. Events already sent stay with PostHog under that random ID. Analytics and Verenu service checks stay off until you accept the terms again.
      </p>
    </Disclosure>
    {#if consentStore.githubLoginLeft}
      <div class="github-left" role="alert">
        <p class="ui-modal-copy consent-error">Nothing is deleted yet. GitHub did not confirm that your login is canceled, so it may still work there. Remove Verenu on GitHub's page, or delete your data anyway.</p>
        {#if githubState.signIn.manageUrl}<button type="button" class="btn-ghost btn-compact" onclick={() => void openExternal(githubState.signIn.manageUrl ?? '')}>Manage Verenu on GitHub</button>{/if}
      </div>
    {/if}
    {#if consentStore.error}<p class="ui-modal-copy consent-error" role="alert">{consentStore.error}</p>{/if}
    {#snippet footer()}
      <button bind:this={cancelButton} class="btn-ghost" onclick={() => (confirmOpen = false)} disabled={consentStore.busy}>Cancel</button>
      <button class="btn-danger" onclick={confirmDelete} disabled={consentStore.busy}>
        {consentStore.busy ? 'Deleting…' : consentStore.githubLoginLeft ? 'Delete anyway' : 'Delete my data'}
      </button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .consent-actions { display: flex; flex-wrap: wrap; align-items: center; justify-content: flex-end; gap: 8px 16px; }
  .install-id { display: inline-block; margin-top: 8px; padding: 3px 8px; border: 1px solid var(--line); border-radius: var(--r-sm, 6px); background: var(--paper-2); color: var(--ink-soft); font-size: 12px; user-select: all; word-break: break-all; }
  .consent-error { color: var(--danger); }
  .github-left { margin-top: var(--s-2); }
  .github-left button { margin-top: 8px; }
  p + :global(.disclosure) { margin-top: var(--s-2); }
</style>
