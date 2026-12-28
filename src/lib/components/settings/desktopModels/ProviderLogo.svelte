<script lang="ts">
  import { presetLogoHtml } from '../../../customProviderLogos';
  import { presetForUrl } from '../../../customProviderPresets';
  import { customProvider } from '../../../customProviders.svelte';
  import type { ProviderId } from '../../../settings';
  import { getProviderLogo, getProviderPlate } from '../../../setup/ProviderLogos';
  import Icon from '../../Icon.svelte';
  import { providerDisplayLabel } from '../models';
  import ProviderTile from '../ProviderTile.svelte';

  /** The logo of a provider. `local` is this computer. */
  let { id, size = 28 }: { id: ProviderId; size?: number } = $props();

  const own = $derived(customProvider(id));
  const preset = $derived(own && presetForUrl(own.base_url, own.protocol));
</script>

{#if id === 'local'}
  <span class="bare" style:width="{size}px" style:height="{size}px" style:border-radius="{Math.round(size * 0.26)}px" aria-hidden="true"><Icon name="laptop" size={Math.round(size * 0.55)} /></span>
{:else if own}
  <ProviderTile name={own.name} logo={presetLogoHtml(preset?.id)} color={preset?.color} {size} />
{:else}
  <ProviderTile name={providerDisplayLabel(id)} logo={getProviderLogo(id)} plate={getProviderPlate(id)} {size} />
{/if}

<style>
  .bare { display: grid; flex: none; place-items: center; box-shadow: inset 0 0 0 1px var(--line-strong); color: var(--ink); }
</style>
