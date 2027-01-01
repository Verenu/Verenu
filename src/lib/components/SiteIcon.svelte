<script lang="ts" module>
  import { invoke } from '../tauri';
  import { createIconCache } from '../iconCache';

  const siteIconCache = createIconCache();

  function normalizeHost(input: string): string {
    const trimmed = input.trim().toLowerCase();
    if (!trimmed) return '';
    const withoutScheme = trimmed.includes('://') ? trimmed.slice(trimmed.indexOf('://') + 3) : trimmed;
    const host = withoutScheme.split(/[/?#]/)[0]?.split('@').pop()?.split(':')[0] ?? '';
    return host.replace(/^\.+|\.+$/g, '');
  }

  function loadSiteIcon(domain: string, savedOnly: boolean): Promise<string | null> {
    const host = normalizeHost(domain);
    if (!host) return Promise.resolve(null);
    if (savedOnly) return siteIconCache.get(`saved:${host}`, () => invoke<string | null>('get_site_icon', { domain: host, savedOnly }));
    return siteIconCache.get(host, () => invoke<string | null>('get_site_icon', { domain: host }));
  }
</script>

<script lang="ts">
  import { siteLogo } from '../placeLogos';
  import Icon from './Icon.svelte';
  import PlaceLogo from './PlaceLogo.svelte';

  let { domain, size = 16, savedOnly = false }: {
    domain: string;
    size?: number;
    /** Shows an icon this device already has, and asks for nothing online. */
    savedOnly?: boolean;
  } = $props();

  const logo = $derived(siteLogo(domain));
  let dataUri = $state<string | null>(null);

  $effect(() => {
    dataUri = null;
    if (logo) return;
    let cancelled = false;
    loadSiteIcon(domain, savedOnly).then((uri) => {
      if (!cancelled) dataUri = uri;
    });
    return () => {
      cancelled = true;
    };
  });
</script>

{#if logo}
  <PlaceLogo {logo} {size} />
{:else if dataUri}
  <img
    class="site-icon"
    src={dataUri}
    alt=""
    style="width: {size}px; height: {size}px;"
    onerror={() => (dataUri = null)}
  />
{:else}
  <span class="site-icon site-icon-fallback" style="width: {size}px; height: {size}px;" aria-hidden="true">
    <Icon name="globe" size={Math.round(size * 0.75)} />
  </span>
{/if}

<style>
  .site-icon {
    border-radius: 4px;
    flex: 0 0 auto;
    display: block;
    object-fit: contain;
  }
  .site-icon-fallback {
    display: grid;
    place-items: center;
    background: var(--paper-2);
    color: var(--ink-mute);
  }
</style>
