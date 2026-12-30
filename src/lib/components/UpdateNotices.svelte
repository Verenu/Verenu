<script lang="ts">
  import { onMount } from 'svelte';
  import { fade, fly } from 'svelte/transition';
  import { expoOut } from 'svelte/easing';
  import { icons } from '../icons';
  import { formatIpcError } from '../errors';
  import { MOTION_MS, MOTION_PX, motionMs, motionPx } from '../motion';
  import { openExternal } from '../openExternal';
  import { saveSetting } from '../settings';
  import { appStore } from '../stores';
  import { getVersion, invoke, isTauriRuntime } from '../tauri';
  import { isThemeEditorDirty } from '../themeEditor.svelte';
  import { watchUnsavedText } from '../unsavedText';
  import { installAvailableUpdate } from '../updateActions';
  import { listenForRestart, updateCardOpen, updateFlow, wasUpdated } from '../updateFlow.svelte';
  import type { UpdateInfo } from '../stores';
  import Callout, { type CalloutAction } from './Callout.svelte';
  import UpdateProgressBar from './UpdateProgressBar.svelte';

  type Highlights = { items: string[]; url: string };
  /** The window appears first. A slow connection shows the card without a list. */
  const HIGHLIGHTS_WAIT_MS = 2500;

  let unsavedText = $state(false);
  let notInstalled = $state<string | null>(null);
  let retrying = $state(false);
  let whatsNew = $state<{ version: string; items: string[]; url: string } | null>(null);
  let checkedVersion = false;

  const motion = { y: motionPx(MOTION_PX.lift), duration: motionMs(MOTION_MS.base), easing: expoOut };
  const svg = (paths: string) => `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">${paths}</svg>`;

  const version = $derived(updateFlow.version || appStore.updateInfo?.version || '');
  const named = $derived(version ? `Verenu ${version}` : 'Verenu');
  const downloaded = $derived.by(() => {
    const progress = updateFlow.progress;
    if (progress?.phase !== 'downloading' || !progress.total) return null;
    return progress.downloaded / progress.total;
  });
  const failure = $derived(appStore.updateInstallError.replace(/^Could not install the update\.\s*/, ''));

  const restart = $derived.by((): { title: string; text: string; action?: CalloutAction } => {
    const now = (label: string) => ({ label, onclick: () => { void invoke('restart_for_update').catch(() => {}); } });
    switch (updateFlow.restart) {
      case 'dictation': return { title: `${named} is ready`, text: 'It restarts as soon as your dictation is finished.' };
      case 'download': return { title: `${named} is ready`, text: 'It restarts when the model has finished downloading.', action: now('Restart now') };
      case 'unsaved': return { title: `${named} is ready`, text: 'You have something open that is not saved. Save or close it, and Verenu restarts by itself.', action: now('Restart without saving') };
      default: return { title: `Restarting into ${named}`, text: 'It comes back the way you left it.' };
    }
  });

  async function retry() {
    try { await installAvailableUpdate(); } catch { /* The card shows what went wrong. */ }
  }

  /** The page can close and open again, so Verenu itself has to forget it too. */
  function dismissNotInstalled() {
    notInstalled = null;
    void invoke('dismiss_failed_update').catch(() => {});
  }

  /** After a restart there is no offer yet, so it is looked up again. */
  async function retryAfterRestart() {
    if (retrying) return;
    retrying = true;
    try {
      const update = await invoke<UpdateInfo | null>('check_for_update');
      dismissNotInstalled();
      if (!update) return;
      appStore.updateInfo = update;
      await retry();
    } catch (error) {
      dismissNotInstalled();
      appStore.updateInstallError = formatIpcError(error, 'Could not check for updates');
    } finally {
      retrying = false;
    }
  }

  function whenVisible(): Promise<void> {
    if (document.visibilityState === 'visible') return Promise.resolve();
    return new Promise((resolve) => {
      const check = () => {
        if (document.visibilityState !== 'visible') return;
        document.removeEventListener('visibilitychange', check);
        resolve();
      };
      document.addEventListener('visibilitychange', check);
    });
  }

  async function greetAfterUpdate(setupComplete: boolean) {
    const current = await getVersion();
    const lastSeen = await invoke<string | null>('get_setting', { key: 'last_seen_version' });
    if (lastSeen === current) return;
    if (!wasUpdated(lastSeen, current, setupComplete)) {
      await saveSetting('last_seen_version', current);
      return;
    }
    await whenVisible();
    const highlights = await Promise.race([
      invoke<Highlights | null>('get_release_highlights').catch(() => null),
      new Promise<null>((resolve) => setTimeout(() => resolve(null), HIGHLIGHTS_WAIT_MS)),
    ]);
    whatsNew = {
      version: current,
      items: highlights?.items ?? [],
      url: highlights?.url ?? 'https://github.com/Verenu/Verenu/releases',
    };
    await saveSetting('last_seen_version', current);
  }

  $effect(() => {
    if (checkedVersion || appStore.setupComplete === null || !isTauriRuntime()) return;
    checkedVersion = true;
    greetAfterUpdate(appStore.setupComplete).catch((error) => console.warn('Could not tell whether Verenu was updated:', error));
  });

  $effect(() => {
    const unsaved = unsavedText || isThemeEditorDirty();
    void invoke('set_unsaved_text', { unsaved }).catch(() => {});
  });

  onMount(() => {
    let stopped = false;
    let stopRestart: (() => void) | undefined;
    const stopText = watchUnsavedText((unsaved) => { unsavedText = unsaved; });
    listenForRestart()
      .then((stop) => { if (stopped) stop(); else stopRestart = stop; })
      .catch((error) => console.error('Could not follow the update restart:', error));
    invoke<string | null>('get_failed_update').then((failed) => { notInstalled = failed ?? null; }).catch(() => {});
    return () => { stopped = true; stopRestart?.(); stopText(); };
  });
</script>

{#if updateCardOpen()}
  <div class="update-card" data-update-card transition:fly={motion}>
    {#if appStore.updateInstalled}
      <Callout severity="info" iconHtml={svg(updateFlow.restart === 'dictation' ? icons.mic : updateFlow.restart === 'unsaved' ? icons.pencil : icons.refresh)} title={restart.title} action={restart.action}>
        {#key restart.text}<span class="swap" in:fade={{ duration: motionMs(MOTION_MS.fast) }}>{restart.text}</span>{/key}
      </Callout>
    {:else if appStore.updateInstallError}
      <Callout severity="error" title={`Verenu was not updated`} action={appStore.updateInfo ? { label: 'Try again', onclick: () => void retry() } : undefined} onDismiss={() => { appStore.updateInstallError = ''; }}>
        {failure}
      </Callout>
    {:else}
      <Callout severity="info" iconHtml={svg(updateFlow.progress?.phase === 'authorizing' ? icons.lock : icons.download)} title={`Updating to ${named}`}>
        <div class="step">
          {#key updateFlow.progress?.phase}<span class="swap" in:fade={{ duration: motionMs(MOTION_MS.fast) }}>{appStore.updateProgress}</span>{/key}
        </div>
        <UpdateProgressBar value={downloaded} label="Update progress" />
      </Callout>
    {/if}
  </div>
{:else if notInstalled}
  <div class="update-card" data-update-card transition:fly={motion}>
    <Callout severity="error" title={`Verenu ${notInstalled} did not install`} action={{ label: retrying ? 'Checking…' : 'Try again', onclick: () => void retryAfterRestart(), disabled: retrying }} onDismiss={dismissNotInstalled}>
      You are still on {appStore.appVersion || 'the version you had'}. Your dictations and settings are unchanged.
    </Callout>
  </div>
{:else if whatsNew}
  {@const news = whatsNew}
  <div class="update-card" data-update-card transition:fly={motion}>
    <Callout severity="info" iconHtml={svg(icons.sparkle)} title={`You're on Verenu ${news.version}`} action={{ label: 'See all changes', onclick: () => void openExternal(news.url) }} onDismiss={() => { whatsNew = null; }} dismissLabel="Close what's new">
      {#if news.items.length > 0}
        <ul>
          {#each news.items as item}<li>{item}</li>{/each}
        </ul>
      {:else}
        The update is installed.
      {/if}
    </Callout>
  </div>
{/if}

<style>
  .update-card {
    width: min(480px, 100%);
    border-radius: var(--r-md);
    background: var(--bg-elev);
    box-shadow: var(--shadow-popover);
    pointer-events: auto;
  }
  .step { margin-bottom: 8px; font-variant-numeric: tabular-nums; }
  .swap { display: block; }
  ul { margin: 2px 0 0; padding: 0 0 0 16px; }
  li + li { margin-top: 3px; }
</style>
