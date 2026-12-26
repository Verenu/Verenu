<script lang="ts">
  /** Compact leaves the versions to the tooltips, for the row in Settings. */
  let { compact = false }: { compact?: boolean } = $props();

  import { privacyUrl, termsUrl } from './consent';
  import { currentVersions } from './consentStore.svelte';
  import { openExternal } from '../openExternal';

  const versions = $derived(currentVersions());
  const termsHref = $derived(termsUrl(versions.termsVersion));
  const privacyHref = $derived(privacyUrl(versions.privacyVersion));

  function open(event: MouseEvent, url: string) {
    event.preventDefault();
    void openExternal(url);
  }
</script>

<ul class="legal-links" class:compact>
  <li>
    <a class="legal-link ui-focus-ring" title="Version {versions.termsVersion}" href={termsHref} onclick={(e) => open(e, termsHref)} target="_blank" rel="noopener noreferrer">Terms of Service</a>
    {#if !compact}<span class="legal-version">version {versions.termsVersion}</span>{/if}
  </li>
  <li>
    <a class="legal-link ui-focus-ring" title="Version {versions.privacyVersion}" href={privacyHref} onclick={(e) => open(e, privacyHref)} target="_blank" rel="noopener noreferrer">Privacy Policy</a>
    {#if !compact}<span class="legal-version">version {versions.privacyVersion}</span>{/if}
  </li>
</ul>

<style>
  .legal-links { display: flex; flex-wrap: wrap; gap: 8px 22px; margin: 0; padding: 0; list-style: none; }
  .legal-links li { display: flex; align-items: baseline; gap: 8px; }
  .legal-link { color: var(--ink-strong); font-size: 13px; font-weight: 600; text-decoration: underline; text-underline-offset: 3px; border-radius: 3px; }
  .compact { gap: 4px 16px; }
  .compact .legal-link { font-weight: 500; }
  .legal-version { color: var(--ink-mute); font-size: 12px; font-variant-numeric: tabular-nums; }
</style>
