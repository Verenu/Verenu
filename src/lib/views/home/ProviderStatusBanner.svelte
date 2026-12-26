<script lang="ts">
  import type { ProviderStatusAlert } from '../../stores';
  import type { ProviderId } from '../../settings';
  import Callout from '../../components/Callout.svelte';
  import { getProviderLogo } from '../../setup/ProviderLogos';

  let { alerts }: { alerts: ProviderStatusAlert[] } = $props();

  function providerLogo(alert: ProviderStatusAlert): string | null {
    const id = alert.providerId.toLowerCase();
    if (!['groq', 'openai', 'google', 'assemblyai', 'openrouter', 'xai', 'local'].includes(id)) return null;
    return getProviderLogo(id as ProviderId);
  }

  async function openDetails(url: string) {
    if (!url.startsWith('https://') && !url.startsWith('http://')) {
      console.warn('Blocked opening non-HTTP(S) URL:', url);
      return;
    }
    try {
      const { open } = await import('@tauri-apps/plugin-shell');
      await open(url);
    } catch {
      window.open(url, '_blank');
    }
  }
</script>

{#each alerts as alert, i (alert.providerId + '-' + i)}
  <Callout
    severity="warning"
    iconHtml={providerLogo(alert)}
    action={alert.detailsUrl ? { label: 'Check status', onclick: () => openDetails(alert.detailsUrl) } : undefined}
  ><strong>{alert.providerName}</strong> {alert.message}</Callout>
{/each}
