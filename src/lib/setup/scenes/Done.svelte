<script lang="ts">
  import { isAndroid } from '../../platform';
  import { desktopShortcut } from '../../shortcutStatus.svelte';
  import { openSetupSettings } from '../../settingsNavigation';
  import { localSttStore } from '../../localSttStore.svelte';
  import { nextDownload, sizeLabel } from '../speechPlan';
  import Extras from './Extras.svelte';
  import Chord from './Chord.svelte';
  import type { DownloadPace } from '../downloadPace.svelte';
  import type { SetupFlow } from '../setupFlow.svelte';
  import type { SetupPermissions } from '../setupPermissions.svelte';

  let { flow, permissions, pace, noMicrophone }: {
    flow: SetupFlow; permissions: SetupPermissions; pace: DownloadPace; noMicrophone: boolean;
  } = $props();

  const kind = $derived(flow.readiness.kind);
  const download = $derived(flow.plan ? nextDownload(flow.plan, localSttStore.models) : null);
  const arriving = $derived(kind === 'downloading' || (kind === 'needs-download' && flow.downloading));

  type Missing = { id: string; name: string; why: string; action?: string; run?: () => void };
  /** Everything that would keep a dictation from working, each with the button that fixes it. */
  const missing = $derived.by((): Missing[] => {
    const list: Missing[] = [];
    if (arriving) list.push({ id: 'model', name: `Speech model, ${Math.round(pace.progress * 100)}%`, why: 'The download carries on after you open Verenu.' });
    else if (kind === 'download-failed') list.push({ id: 'model', name: 'Speech model', why: 'The download stopped.', action: 'Try again', run: () => { flow.retryDownload(); flow.go('try'); } });
    else if (kind === 'needs-key' || kind === 'key-rejected') list.push({ id: 'key', name: 'API key', why: kind === 'needs-key' ? 'No key is saved yet.' : 'The saved key was refused.', action: 'Add a key', run: () => flow.go('key') });
    else if (kind !== 'ready' && kind !== 'checking') {
      list.push(download
        ? { id: 'model', name: 'Speech model', why: 'It turns your voice into words. Free, no account.', action: `Download, ${sizeLabel(download.sizeMb)}`, run: () => { flow.chooseDevice(); flow.go(permissions.microphoneGranted ? 'try' : 'microphone'); } }
        : { id: 'model', name: flow.plan === null ? 'API key' : 'Speech model', why: 'Verenu has no way to turn your voice into words.', action: 'Choose', run: () => flow.go('engine') });
    }
    for (const item of permissions.items) {
      if (!item.required || item.state === 'granted' || item.state === 'checking') continue;
      list.push({ id: item.id, name: item.name, why: item.state === 'managed' ? 'Turned off by whoever manages this device.' : item.why, action: item.state === 'managed' ? undefined : 'Allow', run: () => flow.go(item.id === 'microphone' ? 'microphone' : 'typing') });
    }
    if (noMicrophone) list.push({ id: 'device', name: 'Microphone', why: 'None is connected.' });
    if (!isAndroid && desktopShortcut('dictation')?.active === null) list.push({ id: 'shortcut', name: 'Shortcut', why: 'Your desktop has not turned on the dictation shortcut.', action: 'Set it up', run: () => openSetupSettings('general') });
    return list;
  });
  /** Only waiting is left, so there is nothing to warn about. */
  const onlyWaiting = $derived(missing.length === 1 && arriving);
  /** Dictation itself works, only the key to start it is off. */
  const onlyShortcut = $derived(missing.length === 1 && missing[0].id === 'shortcut');
</script>

{#if missing.length}
  <h1 tabindex="-1">{onlyWaiting ? 'Verenu is still getting ready.' : onlyShortcut ? 'One thing left: the shortcut.' : "Verenu can't write yet."}</h1>
  <div data-testid="setup-missing">
    <ul>
      {#each missing as item, i (item.id)}
        <li>
          <span><strong>{item.name}</strong>{item.why}</span>
          {#if item.action}<button class={i === 0 ? 'btn-primary' : 'btn-ghost'} data-primary={i === 0 || undefined} onclick={item.run}>{item.action}</button>{/if}
        </li>
      {/each}
    </ul>
    <div class="acts">
      {#if arriving}<button class="btn-primary main" data-primary onclick={() => flow.go('try')}>Practice meanwhile</button>{/if}
      <button class="btn-quiet main" disabled={flow.finishing} onclick={() => flow.finish()}>{onlyWaiting ? 'Open Verenu' : 'Open Verenu anyway'}</button>
    </div>
    {@render problem()}
    {#if !isAndroid}<Extras sends={onlyWaiting || onlyShortcut} />{/if}
  </div>
{:else}
  <h1 tabindex="-1">{#if isAndroid}Tap the button above your keyboard.{:else}Hold <Chord /> in any app.{/if}</h1>
  <div data-testid="setup-ready">
    <p>{isAndroid ? 'Open any app, tap where you type, and talk.' : 'Talk, let go, and your words appear where your cursor is. Verenu waits in the background.'}</p>
    <div class="acts">
      <button class="btn-primary main" data-primary disabled={flow.finishing || kind === 'checking'} onclick={() => flow.finish()}>Open Verenu</button>
      {#if flow.engineReady}<button class="btn-quiet main" onclick={() => flow.go('choices', 'jumped')}>Change my choices</button>{/if}
    </div>
    {@render problem()}
    {#if !isAndroid}<Extras />{/if}
  </div>
{/if}

{#snippet problem()}
  {#if flow.saveError}
    <p class="note bad" role="alert">{flow.saveError} {#if flow.conflict}<button class="ui-link" onclick={() => location.reload()}>Reload setup</button>{/if}</p>
  {/if}
{/snippet}

<style>
  ul { display: grid; margin: 0; padding: 0; list-style: none; }
  li { display: flex; align-items: center; justify-content: space-between; gap: 16px; padding: 12px 0; border-bottom: 1px solid var(--line); font-size: 14px; line-height: 1.4; }
  li strong { display: block; color: var(--ink); font-size: 15px; font-weight: 500; font-variant-numeric: tabular-nums; }
  li button { flex: none; min-height: 40px; }
  .bad { color: var(--danger); }
</style>
