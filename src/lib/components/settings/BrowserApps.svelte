<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { slide } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import { invoke } from '../../tauri';
  import { formatIpcError } from '../../errors';
  import { icons } from '../../icons';
  import type { BrowserApps } from '../../appAccess';
  import { MOTION_MS, motionMs } from '../../motion';
  import IntegrationRow, { type IntegrationProblem, type IntegrationState } from './IntegrationRow.svelte';

  let current = $state<BrowserApps | null>(null);
  let draft = $state('');
  let busy = $state(false);
  let error = $state('');
  let open = $state(false);
  let input = $state<HTMLInputElement | null>(null);
  const supported = $derived(current?.browsers.filter((browser) => browser.detected && browser.supported !== false) ?? []);
  const unsupported = $derived(current?.browsers.filter((browser) => browser.detected && browser.supported === false) ?? []);
  const active = $derived(!!current?.apps.length);
  const missing = $derived(active ? supported.filter((browser) => !browser.registered).map(({ name }) => name) : []);
  const status = $derived.by((): IntegrationState | null => {
    if (!current?.apps.length) return null;
    return { tone: missing.length || !supported.length ? 'warn' : 'ok', text: `${current.apps.length} ${current.apps.length === 1 ? 'app' : 'apps'} added` };
  });
  const problem = $derived.by((): IntegrationProblem | null => {
    if (!current && error) return { text: error, action: { label: 'Try again', onclick: () => { error = ''; void load(); } } };
    if (current && missing.length) return { text: `Not set up in ${missing.join(', ')}.`, action: { label: 'Set up again', disabled: busy, onclick: () => void save(current!.apps) } };
    return null;
  });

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

  function toggle() {
    open = !open;
    if (open) void tick().then(() => input?.focus());
  }

  onMount(() => { void load(); });
</script>

<IntegrationRow name="Browser apps" label="Browser apps" purpose="Choose which apps in your browser may ask. You still allow each one." target="browser-apps" {busy} {status} {problem} action={current ? manage : undefined}>
  {#snippet icon()}<svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">{@html icons.browser}</svg>{/snippet}

  {#if current && open}
    <div id="browser-apps-form" transition:slide={{ duration: motionMs(MOTION_MS.base), easing: cubicOut }}>
      <form class="int-form" onsubmit={add}>
        <label for="browser-app-id">App ID</label>
        <div class="int-row">
          <input bind:this={input} id="browser-app-id" class="ui-input" bind:value={draft} placeholder="32 letters" maxlength="80" autocomplete="off" autocapitalize="none" spellcheck="false" disabled={busy} aria-describedby="browser-app-help" oninput={() => { error = ''; }} />
          <button type="submit" class="btn-primary" disabled={busy || !draft.trim()}>Add</button>
        </div>
        <p id="browser-app-help" class="int-help">The app shows its ID, or look on your browser's extensions page. Add only apps you trust.</p>
      </form>
      {#if active}
        <ul class="apps" aria-label="Browser apps you added">
          {#each current.apps as id (id)}
            <li>
              <code>{id}</code>
              <button type="button" class="btn-ghost btn-compact" aria-label={`Remove ${id}`} disabled={busy} onclick={() => void remove(id)}>Remove</button>
            </li>
          {/each}
        </ul>
        <p class="int-help">Removing an ID stops new connections. An app that already has access keeps it until you remove it above.</p>
      {/if}
      {#if supported.length || unsupported.length}
        <ul class="browsers" aria-label="Browsers found">
          {#each supported as browser (browser.id)}
            <li><i class="ui-dot" class:ui-dot--ok={active && browser.registered} class:ui-dot--warn={active && !browser.registered} aria-hidden="true"></i>{browser.name}: {!active ? 'found' : browser.registered ? 'set up' : 'not set up'}</li>
          {/each}
          {#each unsupported as browser (browser.id)}
            <li><i class="ui-dot ui-dot--warn" aria-hidden="true"></i>{browser.name}: not supported</li>
          {/each}
        </ul>
      {:else}
        <p class="int-help">No supported browser found. Verenu works with Chrome, Chromium, Brave, Edge and Vivaldi.</p>
      {/if}
      {#if unsupported.length}<p class="int-help">Flatpak and Snap browsers cannot start other programs, so their apps cannot reach Verenu. Install the browser as a normal package instead.</p>{/if}
    </div>
  {/if}
  {#if current && error}<p class="int-error" role="alert">{error}</p>{/if}
</IntegrationRow>

{#snippet manage()}<button type="button" class="btn-ghost btn-compact" aria-label={open ? 'Close browser apps' : active ? 'Manage browser apps' : 'Add a browser app'} aria-expanded={open} aria-controls="browser-apps-form" onclick={toggle}>{open ? 'Close' : active ? 'Manage' : 'Add'}</button>{/snippet}

<style>
  .apps { list-style: none; margin: 10px 0 0; padding: 0; }
  .apps li { align-items: center; display: flex; gap: 12px; justify-content: space-between; min-height: 40px; }
  .apps li + li { border-top: 1px solid var(--line-soft); }
  .apps code { color: var(--ink); font-family: var(--mono); font-size: 12px; min-width: 0; overflow-wrap: anywhere; }
  .apps button { flex: 0 0 auto; }
  .browsers { color: var(--ink-soft); display: flex; flex-wrap: wrap; font-size: var(--fs-small); gap: 4px 16px; list-style: none; margin: 12px 0 0; padding: 0; }
  .browsers li { align-items: center; display: flex; gap: 7px; }
</style>
