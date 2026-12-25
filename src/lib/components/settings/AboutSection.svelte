<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke, emit } from '../../tauri';
  import { formatIpcError } from '../../errors';
  import { appStore, type UpdateInfo } from '../../stores';
  import { saveSetting } from '../../settings';
  import Toggle from '../Toggle.svelte';
  import { modalFocusTrap } from '../../modalFocus';
  import { modalBackdrop, modalCard, MOTION_PX, motionPx } from '../../motion';
  import GatedButton from '../../legal/GatedButton.svelte';
  import ConsentHint from '../../legal/ConsentHint.svelte';
  import { consentBlocked, requireConsent, handleConsentError } from '../../legal/consentStore.svelte';
  import { installAvailableUpdate, updateActionLabel } from '../../updateActions';
  import { openExternal } from '../../openExternal';
  import { feedbackUrl } from '../../feedback';

  let { appVersion }: { appVersion: string } = $props();

  type UpdateCheckState = 'idle' | 'checking' | 'up-to-date' | 'available';
  let updateCheckState: UpdateCheckState = $state('idle');
  let updateCheckError = $state('');
  let checkGeneration = 0;
  let versionTapCount = $state(0);
  let versionTapTimer: ReturnType<typeof setTimeout> | null = null;
  let devModeHintVisible = $state(false);
  let confirmBetaUpdates = $state(false);
  let betaCancelButton = $state<HTMLButtonElement | null>(null);

  const SOURCE_REPO = 'Verenu/Verenu';
  const WEBSITE_URL = 'https://verenu.com';
  const feedbackLink = $derived(feedbackUrl(appVersion));

  $effect(() => {
    if (appStore.updateInfo) updateCheckState = 'available';
  });

  onMount(() => {
    const channelRevision = appStore.updateChannelRevision;
    const channelChanging = appStore.updateChannelChanging;
    invoke<boolean | null>('get_setting', { key: 'beta_updates_enabled' })
      .then((value) => {
        if (channelChanging || appStore.updateChannelChanging || channelRevision !== appStore.updateChannelRevision) return;
        appStore.betaUpdatesEnabled = value ?? /-(beta|nightly|dev)/i.test(appVersion);
      })
      .catch((error) => console.error('Failed to load beta update setting:', error));
  });

  function updateCheckSuperseded(generation: number, channelRevision: number): boolean {
    if (generation !== checkGeneration) return true;
    if (channelRevision !== appStore.updateChannelRevision) {
      updateCheckState = appStore.updateInfo ? 'available' : 'idle';
      return true;
    }
    if (!appStore.updateInstalling && !appStore.updateInstalled && !appStore.updateChannelChanging) return false;
    updateCheckState = appStore.updateInfo ? 'available' : 'idle';
    return true;
  }

  async function checkForUpdateManual() {
    if (appStore.updateInstalling || appStore.updateInstalled || appStore.updateChannelChanging) return;
    const generation = ++checkGeneration;
    const channelRevision = appStore.updateChannelRevision;
    updateCheckState = 'checking';
    updateCheckError = '';
    appStore.updateInstallError = '';
    try {
      const update = await invoke<UpdateInfo | null>('check_for_update');
      if (updateCheckSuperseded(generation, channelRevision)) return;
      if (update) {
        try { await saveSetting('update_dismissed_version', null); } catch {}
        if (updateCheckSuperseded(generation, channelRevision)) return;
        appStore.updateInfo = update;
        updateCheckState = 'available';
      } else {
        appStore.updateInfo = null;
        updateCheckState = 'up-to-date';
      }
    } catch (err) {
      if (updateCheckSuperseded(generation, channelRevision)) return;
      updateCheckState = 'idle';
      updateCheckError = formatIpcError(err, 'Could not check for updates');
      if (!handleConsentError(err, checkForUpdateManual)) void emit('verenu:error', formatIpcError(err, 'Could not check for updates'));
    }
  }

  function handleBetaUpdatesToggle(value: boolean) {
    if (value) {
      confirmBetaUpdates = true;
      return;
    }
    void setBetaUpdates(false);
  }

  let betaUpdatesError = $state(false);

  async function setBetaUpdates(value: boolean) {
    if (appStore.updateChannelChanging || appStore.updateInstalling || appStore.updateInstalled) return;
    const previous = appStore.betaUpdatesEnabled;
    appStore.updateChannelChanging = true;
    appStore.updateChannelRevision += 1;
    let refresh = false;
    appStore.betaUpdatesEnabled = value;
    try {
      try {
        await saveSetting('beta_updates_enabled', value);
      } catch (error) {
        appStore.betaUpdatesEnabled = previous;
        betaUpdatesError = true;
        console.error('Failed to save beta update setting:', error);
        return;
      }

      try { await saveSetting('update_dismissed_version', null); } catch {}
      try { await saveSetting('update_notified_version', null); } catch {}
      appStore.updateInfo = null;
      checkGeneration += 1;
      updateCheckState = 'idle';
      refresh = true;
    } finally {
      appStore.updateChannelChanging = false;
    }
    if (refresh) await checkForUpdateManual();
  }

  async function confirmEnableBetaUpdates() {
    confirmBetaUpdates = false;
    await setBetaUpdates(true);
  }

  function handleBetaModalKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape' && confirmBetaUpdates) {
      event.preventDefault();
      event.stopPropagation();
      confirmBetaUpdates = false;
    }
  }

  async function handleInstall() {
    try {
      await installAvailableUpdate();
    } catch (e) {
      console.error('Install failed:', e);
      if (!handleConsentError(e, handleInstall)) void emit('verenu:error', appStore.updateInstallError || formatIpcError(e, 'Could not install the update'));
    }
  }

  function rerunSetup() {
    appStore.setupComplete = false;
  }

  function handleVersionTap() {
    if (appStore.devModeEnabled) return;
    versionTapCount += 1;
    if (versionTapTimer) clearTimeout(versionTapTimer);
    versionTapTimer = setTimeout(() => {
      versionTapCount = 0;
    }, 2600);
    if (versionTapCount >= 10) {
      appStore.devModeEnabled = true;
      versionTapCount = 0;
      if (versionTapTimer) {
        clearTimeout(versionTapTimer);
        versionTapTimer = null;
      }
      devModeHintVisible = true;
      setTimeout(() => {
        devModeHintVisible = false;
      }, 1800);
    }
  }
</script>

<svelte:window onkeydown={handleBetaModalKeydown} />

{#snippet external()}<svg viewBox="0 0 16 16" width="11" height="11" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6 3.5H3.5v9h9V10M9 3.5h3.5V7M12.5 3.5 7 9"/></svg>{/snippet}

<h2 class="settings-h">About</h2>

<h3 class="settings-subhead first">Updates</h3>
<div class="setting-row" data-setting-target="about-updates">
  <div>
    <div class="label">Version</div>
    <div class="desc"><button class="version-tap" data-setting-target="about-version" onclick={handleVersionTap}>v{appVersion}</button></div>
    {#if devModeHintVisible}<div class="desc dev-hint">Developer mode enabled for this session.</div>{/if}
    <ConsentHint feature="Update checks" thenEnable={checkForUpdateManual} />
    <div role="status" aria-live="polite">
    {#if appStore.updateInstallError || updateCheckError}
      <div class="desc">{appStore.updateInstallError || updateCheckError}</div>
      {#if appStore.updateInstalled && appStore.updateProgress}
        <div class="desc">{appStore.updateProgress}</div>
      {/if}
    {:else if appStore.updateProgress}
      <div class="desc">{appStore.updateProgress}</div>
    {/if}
    {#if updateCheckState === 'up-to-date'}
      <div class="update-status-wrap">
        <div class="desc update-ok update-status">You're on the latest version</div>
      </div>
    {:else if updateCheckState === 'available' && appStore.updateInfo}
      <div class="update-status-wrap">
        {#if !appStore.updateInstalled}<div class="desc update-available update-status">v{appStore.updateInfo.version} is available</div>{/if}
        {#if appStore.updateInfo.installHint && !appStore.updateInstalled}
          <div class="desc">{appStore.updateInfo.installHint}</div>
        {/if}
      </div>
    {/if}
    </div>
  </div>
  <div class="update-controls">
    {#if updateCheckState === 'available' && appStore.updateInfo}
      <GatedButton class="btn-ghost" onclick={handleInstall} disabled={appStore.updateInstalling || appStore.updateInstalled || appStore.updateChannelChanging}>
        {appStore.updateInstalled ? 'Installed' : appStore.updateInstalling
          ? (appStore.updateInfo?.installMode === 'download' ? 'Opening…' : 'Updating…')
          : updateActionLabel(appStore.updateInfo, false)}
      </GatedButton>
      {#if !appStore.updateInstalled}
        <GatedButton class="btn-ghost" onclick={checkForUpdateManual} disabled={appStore.updateInstalling || appStore.updateChannelChanging}>
          Check for Updates
        </GatedButton>
      {/if}
    {:else}
      <GatedButton
        class="btn-ghost"
        onclick={checkForUpdateManual}
        disabled={updateCheckState === 'checking' || appStore.updateInstalling || appStore.updateInstalled || appStore.updateChannelChanging}
      >
        {updateCheckState === 'checking' ? 'Checking…' : 'Check for Updates'}
      </GatedButton>
    {/if}
  </div>
</div>
<div class="setting-row" data-setting-target="about-beta">
  <div>
    <div class="label">Beta updates</div>
    <div class="desc">Try early releases from the master branch. Expect bugs and possible data loss.</div>
    <ConsentHint feature="Beta updates" thenEnable={() => handleBetaUpdatesToggle(true)} />
  </div>
  <Toggle checked={appStore.betaUpdatesEnabled && !consentBlocked()} gated={consentBlocked()} disabled={appStore.updateInstalling || appStore.updateInstalled || appStore.updateChannelChanging} onchange={(v) => (v ? requireConsent(() => handleBetaUpdatesToggle(true)) : handleBetaUpdatesToggle(false))} label="Beta updates" bind:error={betaUpdatesError} />
</div>


<div class="setting-row" data-setting-target="about-setup">
  <div>
    <div class="label">Setup</div>
    <div class="desc">Review your provider, key, and defaults again.</div>
  </div>
  <button class="btn-ghost" onclick={rerunSetup}>Re-run setup</button>
</div>

<h3 class="settings-subhead">Links</h3>
{#if feedbackLink}
  <div class="setting-row" data-setting-target="about-feedback">
    <div><div class="label">Feedback</div><div class="desc">Report a problem in a short form. Your app version and OS are included.</div></div>
    <button class="btn-ghost link-btn" onclick={() => openExternal(feedbackLink)}>Send feedback{@render external()}</button>
  </div>
{/if}
<div class="setting-row" data-setting-target="about-website">
  <div><div class="label">Website</div><div class="desc">Guides, downloads, and release notes.</div></div>
  <button class="btn-ghost link-btn" onclick={() => openExternal(WEBSITE_URL)}>verenu.com{@render external()}</button>
</div>
<div class="setting-row" data-setting-target="about-source">
  <div><div class="label">Source</div><div class="desc" data-setting-target="about-license">Open source under the MIT license.</div></div>
  <button class="btn-ghost link-btn" onclick={() => openExternal(`https://github.com/${SOURCE_REPO}`)}>github.com/{SOURCE_REPO}{@render external()}</button>
</div>

{#if confirmBetaUpdates}
  <button class="modal-backdrop" aria-label="Close dialog" onclick={() => (confirmBetaUpdates = false)} in:modalBackdrop={{ duration: 180 }} out:modalBackdrop={{ duration: 160 }}></button>
  <div
    class="modal-card"
    use:modalFocusTrap={{
      active: confirmBetaUpdates,
      initialFocus: () => betaCancelButton,
    }}
    role="dialog"
    aria-modal="true"
    aria-labelledby="beta-updates-confirm-title"
    tabindex="-1"
    in:modalCard={{ duration: 220, distance: motionPx(MOTION_PX.panel), scaleFrom: 0.97 }}
    out:modalCard={{ duration: 160, distance: motionPx(MOTION_PX.nudge), scaleFrom: 0.985 }}
  >
    <div class="modal-header">
      <h2 id="beta-updates-confirm-title" class="modal-title">Enable beta updates?</h2>
    </div>
    <div class="modal-body">
      <p class="confirm-copy">
        Beta releases contain unfinished code from the master branch. They can be unstable,
        break features, or cause data loss. Only enable this if you want to test early builds.
      </p>
    </div>
    <div class="modal-footer">
      <div class="footer-actions">
        <button bind:this={betaCancelButton} class="btn-ghost" onclick={() => (confirmBetaUpdates = false)}>Cancel</button>
        <button class="btn-primary" onclick={confirmEnableBetaUpdates} disabled={appStore.updateChannelChanging}>Enable beta updates</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .update-controls { display: flex; flex-wrap: wrap; justify-content: flex-end; gap: 8px; }
  .link-btn { align-items: center; display: inline-flex; gap: 6px; }
  .link-btn svg { color: var(--ink-mute); }
  .version-tap {
    border: none;
    background: transparent;
    padding: 0;
    color: inherit;
    font: inherit;
    cursor: default;
  }
  .dev-hint {
    color: var(--ink-faint);
  }
  .update-ok { color: var(--success); }
  .update-available { color: var(--accent); }

  .update-status-wrap {
    overflow: hidden;
  }

  .update-status {
    animation: update-drop 260ms cubic-bezier(0.22, 1, 0.36, 1) both;
  }

  .modal-backdrop {
    position: fixed;
    inset: 0;
    border: 0;
    padding: 0;
    appearance: none;
    background: var(--overlay);
    z-index: 50;
    outline: none;
  }
  .modal-card {
    position: fixed;
    top: 50%;
    left: 50%;
    translate: -50% -50%;
    z-index: 51;
    isolation: isolate;
    background: var(--bg-elev);
    border: 1px solid var(--line);
    border-radius: var(--r-lg);
    width: min(420px, calc(100vw - 40px));
    box-shadow: var(--shadow-elev);
    overflow: hidden;
  }
  .modal-header { padding: 20px 20px 0; }
  .modal-title {
    font-family: var(--sans);
    font-size: 17px;
    font-weight: 600;
    letter-spacing: -0.01em;
    color: var(--ink);
    margin: 0;
  }
  .modal-body { padding: 10px 20px 18px; }
  .confirm-copy {
    margin: 0;
    font-size: 13px;
    line-height: 1.5;
    color: var(--ink-soft);
  }
  .modal-footer { padding: 0 20px 20px; }
  .footer-actions { display: flex; justify-content: flex-end; gap: 8px; }

  @keyframes update-drop {
    from {
      opacity: 0;
      transform: translateY(-6px);
    }
    to {
      opacity: 1;
      transform: translateY(0);
    }
  }
</style>
