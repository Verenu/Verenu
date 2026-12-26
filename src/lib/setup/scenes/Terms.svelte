<script lang="ts">
  import Callout from '../../components/Callout.svelte';
  import Toggle from '../../components/Toggle.svelte';
  import LegalLinks from '../../legal/LegalLinks.svelte';
  import { consentStore } from '../../legal/consentStore.svelte';
  import type { SetupFlow } from '../setupFlow.svelte';

  let { flow }: { flow: SetupFlow } = $props();
  const update = $derived(consentStore.state?.status === 'update_required');
  const busy = $derived(consentStore.busy || flow.answering);
  const error = $derived(flow.termsError || (consentStore.error ? `Could not save your choice. ${consentStore.error}` : ''));
</script>

<h1 tabindex="-1">{update ? 'The small print changed.' : 'First, the small print.'}</h1>
<div class="terms" data-testid="legal-consent-screen" data-mode={update ? 'update' : 'first'}>
  <p>Verenu's terms cover two things only: product analytics, and Verenu's own service (api.verenu.com). Your own API key or a speech model on this device never depends on them.</p>
  <p>If you accept, both turn on, and Verenu records your acceptance with a random install ID. If you skip, both stay off and dictation works the same. You can change this in Settings under Privacy.</p>
  <p>Never collected: audio, transcripts, cleaned text, prompts, clipboard contents, or credentials.</p>
  <div class="switch">
    <Toggle checked={flow.shareAnalytics} label="Share product analytics if I accept" disabled={busy} onchange={(value) => (flow.shareAnalytics = value)} />
    <span aria-hidden="true">Share product analytics if I accept</span>
  </div>
  <div class="links"><LegalLinks /></div>
  <!-- Neither answer is the better one, so neither looks like it. -->
  <div class="acts even">
    <button class="btn-ghost main" disabled={busy} onclick={() => flow.answerTerms(true)}>Accept</button>
    <button class="btn-ghost main" disabled={busy} onclick={() => flow.answerTerms(false)}>Skip</button>
  </div>
  {#if consentStore.deletionConfirmed}<Callout severity="info" compact data-testid="deletion-confirmed">Deletion confirmed. The server confirmed it deleted the record it held for this install.</Callout>{/if}
  {#if consentStore.notice}<Callout severity="warning" compact data-testid="consent-notice">{consentStore.notice}</Callout>{/if}
  {#if error}<Callout severity="error" compact role="alert">{error}</Callout>{/if}
</div>

<style>
  .terms { display: grid; gap: 12px; }
  .terms p { max-width: 56ch; font-size: 15px; }
  .switch { display: flex; align-items: center; gap: 12px; min-height: 32px; margin-top: 4px; font-size: 15px; color: var(--ink); }
  .even { max-width: 360px; margin-top: 6px; }
  .even .main { flex: 1 1 0; }
  .links { margin-top: 4px; }
  /* A short window has width to spare, so everything, the switch and the links included, fits above the answers. */
  @media (max-height: 699px) and (min-width: 760px) {
    .terms { grid-column: 1 / -1; }
    .terms p { max-width: 96ch; font-size: 14px; }
  }
  /* On a short window the answers stay in reach while the text scrolls behind them. */
  @media (max-height: 699px) {
    .terms { gap: 10px; }
    .even { position: sticky; z-index: 1; bottom: calc(-24px - var(--safe-bottom, 0px)); max-width: none; margin-top: 0; padding-block: 12px; background: var(--paper); }
    .even .main { max-width: 176px; }
  }
</style>
