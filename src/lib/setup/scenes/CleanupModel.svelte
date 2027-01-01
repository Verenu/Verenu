<script lang="ts">
  import Callout from '../../components/Callout.svelte';
  import Row from '../../components/Row.svelte';
  import { openSetupSettings } from '../../settingsNavigation';
  import { appStore } from '../../stores';
  import { cleanupDownload } from '../cleanupDownload.svelte';
  import { sizeLabel } from '../speechPlan';
  import { computerWord } from '../words';
  import type { SetupFlow } from '../setupFlow.svelte';

  /** The AI that rewrites sentences on this device. Passing it by costs nothing: the built-in rules are on already. */
  let { flow }: { flow: SetupFlow } = $props();

  const model = $derived(flow.cleanupOffer);
  const missingMb = $derived(model ? cleanupDownload.missingMb(model) : 0);
  const planned = $derived(cleanupDownload.planned !== null);
  const description = $derived.by(() => {
    if (flow.localCleanupReady) return `Rewrites on this ${computerWord}.`;
    if (planned && !appStore.isOnline) return 'You are offline. It continues by itself.';
    if (planned) return flow.language === 'en' && flow.cleanupLevel !== 'none' ? 'Basic clean-up runs until it is here.' : 'You can carry on meanwhile.';
    if (model) return `Rewrites on this ${computerWord}. Free, no key.`;
    return flow.localSupported ? `This ${computerWord} has too little memory for it.` : `It can't run on this ${computerWord}.`;
  });
</script>

<Row label="AI clean-up" {description} class="setup-cleanup-model">
  {#if flow.localCleanupReady}
    <span class="state">Ready</span>
  {:else if planned}
    {#if cleanupDownload.running}<span class="state">{Math.floor(cleanupDownload.progress * 100)}%</span>{/if}
    <button class="btn-ghost btn-compact" aria-label="Cancel the AI clean-up download" onclick={() => flow.cancelCleanup()}>Cancel</button>
  {:else if model}
    <button class="btn-ghost btn-compact" onclick={() => flow.downloadCleanup()}>{missingMb ? `Download, ${sizeLabel(missingMb)}` : 'Use it'}</button>
  {:else}
    <button class="btn-ghost btn-compact" onclick={() => openSetupSettings('models')}>Use a cloud service</button>
  {/if}
  {#snippet below()}
    {#if cleanupDownload.error}
      <Callout compact data-testid="cleanup-failed" action={{ label: 'Try again', onclick: () => flow.downloadCleanup() }}>{cleanupDownload.error}</Callout>
    {/if}
  {/snippet}
</Row>

<style>
  .state { color: var(--ink-mute); font-size: 13px; font-variant-numeric: tabular-nums; }
</style>
