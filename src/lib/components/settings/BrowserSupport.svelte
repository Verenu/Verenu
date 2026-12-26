<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '../../tauri';
  import { formatIpcError } from '../../errors';
  import { icons } from '../../icons';
  import type { BrowserSupport } from '../../appAccess';
  import Toggle from '../Toggle.svelte';
  import IntegrationRow from './IntegrationRow.svelte';

  let support = $state<BrowserSupport | null>(null);
  let busy = $state(false);
  let error = $state('');
  const supported = $derived(support?.browsers.filter((browser) => browser.detected && browser.supported !== false) ?? []);
  const unsupported = $derived(support?.browsers.filter((browser) => browser.detected && browser.supported === false) ?? []);
  const missing = $derived(!!support?.enabled && supported.some((browser) => !browser.registered));

  async function load() {
    try { support = await invoke<BrowserSupport>('browser_support_status'); }
    catch (err) { error ||= formatIpcError(err, 'Verenu could not check your browsers.'); }
  }

  async function set(enabled: boolean) {
    if (busy) return;
    busy = true;
    error = '';
    try { support = await invoke<BrowserSupport>('browser_support_set', { enabled }); }
    catch (err) {
      error = formatIpcError(err, enabled ? 'Verenu could not set up every browser.' : 'Verenu could not remove browser support.');
      await load();
    }
    busy = false;
  }

  onMount(() => { void load(); });
</script>

<IntegrationRow name="Browser extension" label="Browser extension support" target="browser-extension" {busy}>
  {#snippet icon()}<svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">{@html icons.browser}</svg>{/snippet}
  {#snippet description()}Let the Verenu extension use dictation in Chrome and similar browsers.{/snippet}
  {#snippet actions()}
    <Toggle checked={support?.enabled ?? false} label="Browser extension support" disabled={busy || !support} onchange={(enabled) => void set(enabled)} />
  {/snippet}

  {#if support}
    {#if supported.length || unsupported.length}
      <ul class="browsers" aria-label="Browsers found">
        {#each supported as browser (browser.id)}
          <li class="int-state">
            <span class="int-dot" class:off={!support.enabled} class:warn={support.enabled && !browser.registered} aria-hidden="true"></span>
            {browser.name}: {!support.enabled ? 'found' : browser.registered ? 'set up' : 'not set up'}
          </li>
        {/each}
        {#each unsupported as browser (browser.id)}
          <li class="int-state"><span class="int-dot warn" aria-hidden="true"></span>{browser.name}: not supported</li>
        {/each}
      </ul>
    {:else}
      <p class="int-help first">No supported browser found. Verenu works with Chrome, Chromium, Brave, Edge and Vivaldi.</p>
    {/if}
    {#if unsupported.length}<p class="int-note">Flatpak and Snap browsers cannot start other programs, so they cannot reach Verenu. Install the browser as a normal package to use the extension.</p>{/if}
    {#if missing}
      <button type="button" class="btn-ghost btn-compact retry" disabled={busy} onclick={() => void set(true)}>Set up again</button>
    {:else if support.enabled && supported.length}
      <p class="int-help">Next, open the Verenu extension in your browser and choose Connect. Verenu then asks you to allow it.</p>
    {/if}
  {:else if !error}
    <p class="int-help first" role="status">Looking for browsers…</p>
  {/if}
  {#if error}
    <p class="int-error" role="alert">{error}</p>
    {#if !support}<button type="button" class="btn-ghost btn-compact retry" onclick={() => { error = ''; void load(); }}>Try again</button>{/if}
  {/if}
</IntegrationRow>

<style>
  .browsers { display: flex; flex-wrap: wrap; gap: 6px 16px; list-style: none; margin: 0; padding: 0; }
  .int-dot.off { background: var(--line-strong); }
  .int-help.first { margin: 0; }
  .retry { margin-top: 10px; }
</style>
