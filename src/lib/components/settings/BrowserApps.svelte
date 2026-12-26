<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '../../tauri';
  import { formatIpcError } from '../../errors';
  import { icons } from '../../icons';
  import type { BrowserApps } from '../../appAccess';
  import IntegrationRow from './IntegrationRow.svelte';

  let current = $state<BrowserApps | null>(null);
  let draft = $state('');
  let busy = $state(false);
  let error = $state('');
  let input = $state<HTMLInputElement | null>(null);
  const supported = $derived(current?.browsers.filter((browser) => browser.detected && browser.supported !== false) ?? []);
  const unsupported = $derived(current?.browsers.filter((browser) => browser.detected && browser.supported === false) ?? []);
  const active = $derived(!!current?.apps.length);
  const missing = $derived(active && supported.some((browser) => !browser.registered));

  async function load() {
    try { current = await invoke<BrowserApps>('browser_apps_status'); }
    catch (err) { error ||= formatIpcError(err, 'Verenu could not check your browsers.'); }
  }

  async function save(apps: string[]) {
    if (busy) return false;
    busy = true;
    error = '';
    try { current = await invoke<BrowserApps>('browser_apps_set', { apps }); }
    catch (err) {
      error = formatIpcError(err, 'Verenu could not set up every browser.');
      await load();
    }
    busy = false;
    return !error;
  }

  async function add(event: SubmitEvent) {
    event.preventDefault();
    if (current && await save([...current.apps, draft.trim()])) draft = '';
  }

  async function remove(id: string) {
    if (!current) return;
    await save(current.apps.filter((app) => app !== id));
    input?.focus();
  }

  onMount(() => { void load(); });
</script>

<IntegrationRow name="Browser apps" label="Browser apps" target="browser-apps" {busy}>
  {#snippet icon()}<svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">{@html icons.browser}</svg>{/snippet}
  {#snippet description()}Apps on this list may ask to use dictation from your browser. You still allow each one.{/snippet}

  {#if current}
    {#if active}
      <ul class="apps" aria-label="Browser apps you added">
        {#each current.apps as id (id)}
          <li>
            <code>{id}</code>
            <button type="button" class="btn-ghost btn-compact" aria-label={`Remove ${id}`} disabled={busy} onclick={() => void remove(id)}>Remove</button>
          </li>
        {/each}
      </ul>
      <p class="int-help">Removing an app here stops new connections. To stop one that is already connected, use Remove access under "Apps that can use dictation".</p>
    {/if}
    <form class="int-form" onsubmit={add}>
      <label for="browser-app-id">App ID</label>
      <div class="int-row">
        <input bind:this={input} id="browser-app-id" class="ui-input" bind:value={draft} placeholder="32 letters" maxlength="80" autocomplete="off" autocapitalize="none" spellcheck="false" disabled={busy} aria-describedby="browser-app-help" oninput={() => { error = ''; }} />
        <button type="submit" class="btn-primary" disabled={busy || !draft.trim()}>Add</button>
      </div>
      <p id="browser-app-help" class="int-help">The app shows its ID, or you can find it on your browser's extensions page. Add only apps you trust.</p>
    </form>
    {#if supported.length || unsupported.length}
      <ul class="browsers" aria-label="Browsers found">
        {#each supported as browser (browser.id)}
          <li class="int-state">
            <span class="int-dot" class:off={!active} class:warn={active && !browser.registered} aria-hidden="true"></span>
            {browser.name}: {!active ? 'found' : browser.registered ? 'set up' : 'not set up'}
          </li>
        {/each}
        {#each unsupported as browser (browser.id)}
          <li class="int-state"><span class="int-dot warn" aria-hidden="true"></span>{browser.name}: not supported</li>
        {/each}
      </ul>
    {:else}
      <p class="int-help">No supported browser found. Verenu works with Chrome, Chromium, Brave, Edge and Vivaldi.</p>
    {/if}
    {#if unsupported.length}<p class="int-note">Flatpak and Snap browsers cannot start other programs, so their apps cannot reach Verenu. Install the browser as a normal package instead.</p>{/if}
    {#if missing}
      <button type="button" class="btn-ghost btn-compact retry" disabled={busy} onclick={() => void save(current!.apps)}>Set up again</button>
    {/if}
  {:else if !error}
    <p class="int-help first" role="status">Looking for browsers…</p>
  {/if}
  {#if error}
    <p class="int-error" role="alert">{error}</p>
    {#if !current}<button type="button" class="btn-ghost btn-compact retry" onclick={() => { error = ''; void load(); }}>Try again</button>{/if}
  {/if}
</IntegrationRow>

<style>
  .apps { display: grid; gap: 8px; list-style: none; margin: 0 0 14px; padding: 0; }
  .apps li { align-items: center; display: flex; gap: 12px; justify-content: space-between; }
  .apps code { color: var(--ink); font-family: var(--mono); font-size: 12px; min-width: 0; overflow-wrap: anywhere; }
  .apps button { flex: 0 0 auto; }
  .browsers { display: flex; flex-wrap: wrap; gap: 6px 16px; list-style: none; margin: 14px 0 0; padding: 0; }
  .int-dot.off { background: var(--line-strong); }
  .int-help.first { margin: 0; }
  .retry { margin-top: 10px; }
</style>
