<script lang="ts">
  import { formatIpcError } from '../../errors';
  import { invoke, isTauriRuntime } from '../../tauri';
  import { isAndroid } from '../../platform';
  import { fly, fade } from 'svelte/transition';
  import { expoOut } from 'svelte/easing';
  import Toggle from '../Toggle.svelte';
  import PrivacyConsentSettings from '../../legal/PrivacyConsentSettings.svelte';
  import ConsentHint from '../../legal/ConsentHint.svelte';
  import { consentBlocked, consentStore, requireConsent } from '../../legal/consentStore.svelte';
  import Dropdown from '../Dropdown.svelte';
  import { loadSettingsSnapshot, saveSetting, type HistoryRetention } from '../../settings';
  import { setServiceChecksEnabled } from '../../serviceStatus';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import RowDetails from './RowDetails.svelte';
  import { animateWidth, MOTION_MS, MOTION_PX, motionMs, motionPx } from '../../motion';

  const historyOptions = ['7 days', '30 days', '90 days', 'Forever'];
  const HISTORY_MENU_ID = 'history-retention-menu';
  let agentAccessMessage = $state('');
  async function revokeAgentAccess() {
    try {
      await invoke('agent_revoke_all');
      agentAccessMessage = 'Agent access revoked.';
    } catch {
      agentAccessMessage = 'Could not revoke agent access.';
    }
  }
  let confirmRetention = $state<{ value: string; count: number } | null>(null);
  type CleanupCacheStatus = {
    entry_count: number;
    payload_bytes: number;
    session: { hits: number; misses: number; provider_calls: number; provider_ms: number };
  } | null;

  let historyRetention = $state('30 days');
  let historyDropdownOpen = $state(false);
  let historyMenuOpensUp = $state(false);
  let serviceChecksEnabled = $state(true);
  let analyticsEnabled = $state(true);
  let modelDetailsOnline = $state(true);
  let localModelDownloads = $state(true);
  let modelDetailsError = $state(false);
  let localModelDownloadsError = $state(false);
  const consentOff = $derived(consentBlocked());
  /** Terms that still need an answer lead the page. Once accepted they are reference material at the end. */
  const termsFirst = $derived(['skipped', 'unanswered', 'update_required', 'deletion_pending'].includes(consentStore.state?.status ?? ''));
  let cleanupCacheEntries = $state(0);
  let cleanupCacheStatus = $state<CleanupCacheStatus>(null);
  let cleanupCacheEnabled = $state(true);
  let savingCleanupCache = $state(false);
  let cleanupCacheError = $state('');
  let cleanupCacheMessage = $state('');
  let clearingCleanupCache = $state(false);
  async function loadSettings() {
    try {
      const settings = await loadSettingsSnapshot();
      if (settings.history_retention) historyRetention = settings.history_retention;
      serviceChecksEnabled = settings.verenu_service_checks_enabled ?? true;
      analyticsEnabled = settings.analytics_enabled ?? true;
      modelDetailsOnline = settings.model_details_online ?? true;
      localModelDownloads = settings.local_model_downloads_enabled ?? true;
      setServiceChecksEnabled(serviceChecksEnabled);
      cleanupCacheEnabled = settings.cleanup_cache_enabled ?? true;
    } catch (err) {
      console.error('PrivacySection load failed:', err);
    }
  }

  async function saveHistoryRetention(value: string) {
    historyRetention = value;
    historyDropdownOpen = false;
    try {
      await saveSetting('history_retention', value as HistoryRetention);
    } catch (err) {
      console.error('saveHistoryRetention failed:', err);
    }
  }

  async function requestHistoryRetention(value: string) {
    historyDropdownOpen = false;
    if (value === historyRetention) return;
    try {
      const count = await invoke<number>('count_old_transcriptions', { retention: value });
      if (count > 0) {
        confirmRetention = { value, count };
      } else {
        await saveHistoryRetention(value);
      }
    } catch (err) {
      console.error('count_old_transcriptions failed:', err);
    }
  }

  async function confirmHistoryRetention() {
    if (!confirmRetention) return;
    const { value } = confirmRetention;
    confirmRetention = null;
    await saveHistoryRetention(value);
  }

  let serviceChecksError = $state(false);

  async function handleServiceChecks(value: boolean) {
    const previous = serviceChecksEnabled;
    serviceChecksEnabled = value;
    if (!value) setServiceChecksEnabled(false);
    try {
      await saveSetting('verenu_service_checks_enabled', value);
      setServiceChecksEnabled(value);
    } catch (err) {
      serviceChecksEnabled = previous;
      serviceChecksError = true;
      setServiceChecksEnabled(previous);
      console.error('save verenu_service_checks_enabled failed:', err);
    }
  }

  let analyticsError = $state(false);

  async function handleAnalytics(value: boolean) {
    const previous = analyticsEnabled;
    analyticsEnabled = value;
    try {
      await saveSetting('analytics_enabled', value);
    } catch (err) {
      analyticsEnabled = previous;
      analyticsError = true;
      console.error('save analytics_enabled failed:', err);
    }
  }

  async function handleModelDetails(value: boolean) {
    const previous = modelDetailsOnline;
    modelDetailsOnline = value;
    try {
      await saveSetting('model_details_online', value);
    } catch (err) {
      modelDetailsOnline = previous;
      modelDetailsError = true;
      console.error('save model_details_online failed:', err);
    }
  }

  async function handleLocalModelDownloads(value: boolean) {
    const previous = localModelDownloads;
    localModelDownloads = value;
    try {
      await saveSetting('local_model_downloads_enabled', value);
    } catch (err) {
      localModelDownloads = previous;
      localModelDownloadsError = true;
      console.error('save local_model_downloads_enabled failed:', err);
    }
  }

  async function clearCleanupCache() {
    if (clearingCleanupCache || savingCleanupCache) return;
    clearingCleanupCache = true;
    cleanupCacheError = '';
    cleanupCacheMessage = '';
    try {
      await invoke<number>('clear_cleanup_cache');
      await refreshCleanupCache();
      cleanupCacheMessage = 'Cache cleared.';
    } catch (err) {
      cleanupCacheError = `Could not clear the cache. ${formatIpcError(err)}`;
    } finally {
      clearingCleanupCache = false;
    }
  }

  async function refreshCleanupCache() {
    cleanupCacheStatus = await invoke<CleanupCacheStatus>('get_cleanup_cache_status');
    cleanupCacheEntries = cleanupCacheStatus?.entry_count ?? 0;
  }

  async function handleCleanupCache(value: boolean) {
    if (savingCleanupCache || clearingCleanupCache) return;
    savingCleanupCache = true;
    cleanupCacheError = '';
    cleanupCacheMessage = '';
    try {
      await saveSetting('cleanup_cache_enabled', value);
      cleanupCacheEnabled = value;
      await refreshCleanupCache();
      cleanupCacheMessage = value ? 'Caching enabled.' : 'Caching disabled and stored results cleared.';
    } catch (err) {
      cleanupCacheEnabled = await invoke<boolean | null>('get_setting', { key: 'cleanup_cache_enabled' })
        .then((enabled) => enabled ?? true).catch(() => cleanupCacheEnabled);
      cleanupCacheError = `Could not update the cache. ${formatIpcError(err)}`;
    } finally {
      savingCleanupCache = false;
    }
  }

  function cacheSize(bytes: number) {
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KiB`;
    return `${(bytes / 1024 / 1024).toFixed(1)} MiB`;
  }

  loadSettings();
  refreshCleanupCache().catch((err) => {
    cleanupCacheError = `Cache status unavailable. ${formatIpcError(err)}`;
  });

  type ImportSummary = {
    settings_applied: number;
    settings_skipped: number;
    dictionary_inserted: number;
    dictionary_skipped: number;
    dictionary_already_existed: number;
    contexts_inserted?: number;
    contexts_already_existed?: number;
    context_conflicts?: number;
    dictionary_corrections_inserted?: number;
    dictionary_corrections_skipped?: number;
    snippets_inserted: number;
    snippets_skipped: number;
    snippets_already_existed: number;
    app_targets_kept?: number;
    app_targets_matched?: number;
    app_targets_dropped?: number;
    sub_apps_imported?: number;
    sub_apps_dropped?: number;
    history_inserted?: number;
    history_existing?: number;
    history_conflicts?: number;
    history_expired?: number;
    history_context_unmatched?: number;
    activity_conflicts?: number;
    website_targets_skipped?: number;
  };

  let exporting = $state(false);
  let exportMsg = $state('');
  let exportMsgKind = $state<'ok' | 'err' | ''>('');
  let importing = $state(false);
  let importMsg = $state('');
  let importMsgKind = $state<'ok' | 'err' | ''>('');
  let fileInput: HTMLInputElement | null = $state(null);
  let historyRetentionButton: HTMLButtonElement | null = $state(null);
  let historyRetentionMenu: HTMLDivElement | null = $state(null);

  $effect(() => {
    if (!historyDropdownOpen) {
      historyMenuOpensUp = false;
      return;
    }

    const frame = requestAnimationFrame(() => {
      const trigger = historyRetentionButton;
      const menu = historyRetentionMenu;
      if (!trigger || !menu) return;

      const triggerRect = trigger.getBoundingClientRect();
      const menuHeight = menu.getBoundingClientRect().height;
      let clipTop = 0;
      let clipBottom = window.innerHeight;
      for (let parent = trigger.parentElement; parent; parent = parent.parentElement) {
        const overflowY = getComputedStyle(parent).overflowY;
        if (overflowY !== 'auto' && overflowY !== 'scroll' && overflowY !== 'hidden' && overflowY !== 'clip') continue;
        const bounds = parent.getBoundingClientRect();
        clipTop = Math.max(clipTop, bounds.top + parent.clientTop);
        clipBottom = Math.min(clipBottom, bounds.top + parent.clientTop + parent.clientHeight);
      }

      const spaceAbove = triggerRect.top - clipTop - 4;
      const spaceBelow = clipBottom - triggerRect.bottom - 4;
      historyMenuOpensUp = menuHeight > spaceBelow && spaceAbove > spaceBelow;
    });
    return () => cancelAnimationFrame(frame);
  });

  async function handleExport() {
    exporting = true;
    exportMsg = '';
    exportMsgKind = '';
    try {
      const path = await invoke<string>('export_data');
      exportMsg = `Saved to ${path}`;
      exportMsgKind = 'ok';
    } catch (err) {
      exportMsg = formatIpcError(err, 'Could not export your backup');
      exportMsgKind = 'err';
    } finally {
      exporting = false;
    }
  }

  async function handleFileSelected(e: Event) {
    const file = (e.target as HTMLInputElement).files?.[0];
    if (!file) return;
    importing = true;
    importMsg = '';
    importMsgKind = '';
    try {
      const json = await file.text();
      const s = await invoke<ImportSummary>('import_data', { json });
      const dictParts = [
        s.dictionary_inserted > 0 ? `${s.dictionary_inserted} added` : '',
        s.dictionary_already_existed > 0 ? `${s.dictionary_already_existed} already on device` : '',
        s.dictionary_skipped > 0 ? `${s.dictionary_skipped} skipped` : '',
      ].filter(Boolean).join(', ') || 'none';
      const snipParts = [
        s.snippets_inserted > 0 ? `${s.snippets_inserted} added` : '',
        s.snippets_already_existed > 0 ? `${s.snippets_already_existed} already on device` : '',
        s.snippets_skipped > 0 ? `${s.snippets_skipped} skipped` : '',
      ].filter(Boolean).join(', ') || 'none';
      const contextTotal = (s.contexts_inserted ?? 0) + (s.contexts_already_existed ?? 0);
      const correctionParts = [
        s.dictionary_corrections_inserted && s.dictionary_corrections_inserted > 0
          ? `${s.dictionary_corrections_inserted} added`
          : '',
        s.dictionary_corrections_skipped && s.dictionary_corrections_skipped > 0
          ? `${s.dictionary_corrections_skipped} skipped`
          : '',
      ].filter(Boolean).join(', ');
      const appParts = [
        (s.app_targets_kept ?? 0) + (s.app_targets_matched ?? 0) > 0
          ? `${(s.app_targets_kept ?? 0) + (s.app_targets_matched ?? 0)} apps linked`
          : '',
        s.app_targets_matched ? `${s.app_targets_matched} matched to apps on this device` : '',
        s.app_targets_dropped ? `${s.app_targets_dropped} unmatched or ambiguous, left out` : '',
        s.sub_apps_imported ? `${s.sub_apps_imported} sub-apps` : '',
        s.sub_apps_dropped ? `${s.sub_apps_dropped} sub-apps left out` : '',
        s.website_targets_skipped ? `${s.website_targets_skipped} websites already assigned elsewhere` : '',
        s.context_conflicts ? `${s.context_conflicts} existing Context settings kept` : '',
      ].filter(Boolean).join(', ');
      const contextParts = contextTotal > 0 || appParts
        ? ` Contexts: ${contextTotal}${appParts ? ` (${appParts})` : ''}.` : '';
      const correctionSummary = correctionParts ? ` Corrections: ${correctionParts}.` : '';
      const historySummary = s.history_inserted || s.history_existing || s.history_conflicts || s.history_expired
        ? ` History: ${s.history_inserted ?? 0} added, ${s.history_existing ?? 0} already on device${s.history_expired ? `, ${s.history_expired} outside your retention period` : ''}${s.history_conflicts ? `, ${s.history_conflicts} with unresolved conflicts` : ''}${s.history_context_unmatched ? `, ${s.history_context_unmatched} without a matching Context` : ''}.`
        : '';
      const activitySummary = s.activity_conflicts
        ? ` ${s.activity_conflicts} activity summaries overlapped or could not be matched; some older totals may be incomplete.`
        : '';
      importMsg = `Applied ${s.settings_applied} settings.${contextParts} Dictionary: ${dictParts}.${correctionSummary} Snippets: ${snipParts}.${historySummary}${activitySummary}`;
      importMsgKind = 'ok';
    } catch (err: unknown) {
      importMsg = formatIpcError(err, 'Could not import this backup');
      importMsgKind = 'err';
    } finally {
      importing = false;
      if (fileInput) fileInput.value = '';
    }
  }
</script>

<h2 class="settings-h">Privacy</h2>

{#if termsFirst}<PrivacyConsentSettings show="terms" />{/if}

<h3 class="settings-subhead" class:first={!termsFirst}>Kept on this device</h3>
<div class="setting-row" data-setting-target="privacy-history">
  <div><div class="label">Transcription history</div><div class="desc">How long Verenu keeps your past dictations.</div></div>
  <Dropdown bind:open={historyDropdownOpen} closeSelector=".history-dropdown">
    <div class="ui-dropdown history-dropdown">
      <button
        bind:this={historyRetentionButton}
        class="ui-dropdown-trigger ui-dropdown-trigger--compact mic-btn"
        type="button"
        use:animateWidth={{ text: historyRetention }}
        onclick={() => (historyDropdownOpen = !historyDropdownOpen)}
        aria-haspopup="listbox"
        aria-expanded={historyDropdownOpen}
        aria-controls={HISTORY_MENU_ID}
        aria-label="Transcription history retention"
      >
        <span>{historyRetention}</span>
        <svg class:open={historyDropdownOpen} width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
          <path d="m6 9 6 6 6-6"/>
        </svg>
      </button>
      {#if historyDropdownOpen}
        <div
          bind:this={historyRetentionMenu}
          id={HISTORY_MENU_ID}
          class="ui-dropdown-menu ui-dropdown-menu--padded mic-menu scroll-styled scroll-thumb-elev"
          class:open-up={historyMenuOpensUp}
          role="listbox"
          tabindex="-1"
          aria-label="History retention options"
          in:fly={{ y: -motionPx(MOTION_PX.nudge), duration: motionMs(MOTION_MS.panel), easing: expoOut }}
          out:fade={{ duration: motionMs(MOTION_MS.fast) }}
        >
          {#each historyOptions as opt}
          <button
            class="ui-dropdown-option mic-item"
            class:active={historyRetention === opt}
            onclick={() => requestHistoryRetention(opt)}
            role="option"
            type="button"
            aria-selected={historyRetention === opt}
          >
            {opt}
          </button>
          {/each}
        </div>
      {/if}
    </div>
  </Dropdown>
</div>
<div class="setting-row" data-setting-target="privacy-cache">
  <div>
    <div class="label">Cleanup cache</div>
    <div class="desc">Remembers cleaned text for a few days so repeats are faster.</div>
    <div class="desc cache-status" data-setting-target="privacy-cache-storage">
      {#if cleanupCacheStatus}
        {cleanupCacheEntries} cached result{cleanupCacheEntries === 1 ? '' : 's'} · {cacheSize(cleanupCacheStatus.payload_bytes)} of text.
      {:else}
        Cache status unavailable.
      {/if}
      {#if cleanupCacheError}<span class="cache-note" role="alert">{cleanupCacheError}</span>{/if}
      {#if cleanupCacheMessage}<span class="cache-note" role="status">{cleanupCacheMessage}</span>{/if}
    </div>
    <RowDetails id="cache-details">
      <p>Results expire after 2 idle days or 7 days total. Turning this off clears them.</p>
      {#if cleanupCacheStatus && cleanupCacheStatus.session.hits + cleanupCacheStatus.session.misses > 0}
        <p>Reused {cleanupCacheStatus.session.hits} of {cleanupCacheStatus.session.hits + cleanupCacheStatus.session.misses} eligible requests this session.</p>
      {/if}
    </RowDetails>
  </div>
  <div class="row-actions">
    <button class="btn-ghost btn-compact" onclick={clearCleanupCache} disabled={clearingCleanupCache || savingCleanupCache}>
      {clearingCleanupCache ? 'Clearing…' : 'Clear Cache'}
    </button>
    <Toggle checked={cleanupCacheEnabled} onchange={handleCleanupCache} label="Cleanup cache" disabled={savingCleanupCache || clearingCleanupCache} />
  </div>
</div>
<div class="setting-row" data-setting-target="privacy-backup">
  <div>
    <div class="label">Back up and restore</div>
    <div class="desc">Save everything to a file, or bring a saved file back. The file contains your private text.</div>
    <RowDetails id="backup-details" label="What is in the file?">
      <p>Settings, Contexts, Insights, and transcription history. API keys are left out.</p>
      <p>Import adds the backup to what is already here. Your history limit can remove old imported entries.</p>
    </RowDetails>
    {#each [{ msg: exportMsg, kind: exportMsgKind }, { msg: importMsg, kind: importMsgKind }] as status}
      {#if status.msg}
        <div class="desc data-status" class:data-ok={status.kind === 'ok'} class:data-err={status.kind === 'err'}>{status.msg}</div>
      {/if}
    {/each}
  </div>
  <div class="row-actions">
    <button class="btn-ghost" onclick={() => fileInput?.click()} disabled={importing || exporting}>{importing ? 'Importing…' : 'Import'}</button>
    <button class="btn-ghost" onclick={handleExport} disabled={exporting || importing}>{exporting ? 'Exporting…' : 'Export'}</button>
  </div>
</div>
<input
  bind:this={fileInput}
  type="file"
  accept=".json"
  style="display:none"
  onchange={handleFileSelected}
/>

<PrivacyConsentSettings show="delete" />

<h3 class="settings-subhead">Online features</h3>
<div class="setting-row" data-setting-target="privacy-analytics">
  <div>
    <div class="label">Share usage analytics</div>
    <div class="desc">Shows which features are used and what fails, under a random ID. Never what you say.</div>
    <RowDetails id="analytics-details" label="What is sent?">
      <p>Feature usage, which settings are on, how reliable dictation is, retries, and use of backup models.</p>
      <p>Dictated content, prompts, clipboard contents, app names, and raw errors are never included.</p>
    </RowDetails>
    <ConsentHint feature="Product analytics" thenEnable={() => handleAnalytics(true)} />
  </div>
  <Toggle checked={analyticsEnabled && !consentOff} gated={consentOff} onchange={(v) => (v ? requireConsent(() => handleAnalytics(true)) : handleAnalytics(false))} label="Share usage analytics" bind:error={analyticsError} />
</div>
<div class="setting-row" data-setting-target="privacy-service-checks">
  <div>
    <div class="label">Outage and service checks</div>
    <div class="desc">Tells you when your AI provider is down.</div>
    <RowDetails id="service-checks-details">
      <p>Verenu asks api.verenu.com for provider status, service health, and global messages in the background. Turn this off to stop those requests. Dictation requests to your AI provider are not affected.</p>
    </RowDetails>
    <ConsentHint feature="Service checks" thenEnable={() => handleServiceChecks(true)} />
  </div>
  <Toggle checked={serviceChecksEnabled && !consentOff} gated={consentOff} onchange={(v) => (v ? requireConsent(() => handleServiceChecks(true)) : handleServiceChecks(false))} label="Outage and service checks" bind:error={serviceChecksError} />
</div>
<div class="setting-row" data-setting-target="privacy-local-downloads">
  <div>
    <div class="label">Local model downloads</div>
    <div class="desc">Lets Verenu download models that run on this device. Ones you already have keep working.</div>
    <RowDetails id="local-downloads-details" label="Where from?">
      <p>Models come from Hugging Face or blob.handy.computer, and the engine that runs them comes from GitHub. Nothing is downloaded until you choose a local model.</p>
    </RowDetails>
  </div>
  <Toggle checked={localModelDownloads && !consentOff} gated={consentOff} onchange={(v) => (v ? requireConsent(() => handleLocalModelDownloads(true)) : handleLocalModelDownloads(false))} label="Local model downloads" bind:error={localModelDownloadsError} />
</div>
<div class="setting-row" data-setting-target="privacy-model-details">
  <div>
    <div class="label">Model details from models.dev</div>
    <div class="desc">Labels each model in the model list. Without it, labels are missing.</div>
    <RowDetails id="model-details-details" label="What is sent?">
      <p>When you open a provider's model list, Verenu downloads a public catalog from models.dev. The request shows your IP address. It contains no dictation or typed text.</p>
    </RowDetails>
  </div>
  <Toggle checked={modelDetailsOnline && !consentOff} gated={consentOff} onchange={(v) => (v ? requireConsent(() => handleModelDetails(true)) : handleModelDetails(false))} label="Model details from models.dev" bind:error={modelDetailsError} />
</div>

{#if !isAndroid && isTauriRuntime()}
  <h3 class="settings-subhead">Agent access</h3>
  <div class="setting-row" data-setting-target="privacy-agent-access">
    <div>
      <div class="label">Connected agents</div>
      <div class="desc">AI agents you allowed to control Verenu. {agentAccessMessage}</div>
      <RowDetails id="agent-access-details"><p>Temporary access lasts up to one hour. Long-term access lasts until you revoke it.</p></RowDetails>
    </div>
    <button class="btn-ghost" onclick={revokeAgentAccess}>Revoke access</button>
  </div>
{/if}

{#if !termsFirst}<PrivacyConsentSettings show="terms" heading="Terms" first={false} />{/if}

{#if confirmRetention}
  <ConfirmDialog
    danger
    title="Delete older history?"
    body={`${confirmRetention.count} dictation${confirmRetention.count === 1 ? ' is' : 's are'} older than this limit and will be deleted. This cannot be undone.`}
    confirmLabel="Delete history"
    oncancel={() => (confirmRetention = null)}
    onconfirm={confirmHistoryRetention}
    restoreFocus={() => historyRetentionButton}
  />
{/if}

<style>
  /* Descriptions on this page use the darker text token to meet WCAG AA contrast. */
  .setting-row .desc { color: var(--ink-soft); }
  .data-ok { color: var(--success); }
  .data-err { color: var(--danger); }
  .data-status {
    animation: data-drop 260ms cubic-bezier(0.22, 1, 0.36, 1) both;
  }
  @keyframes data-drop {
    from { opacity: 0; transform: translateY(-6px); }
    to   { opacity: 1; transform: translateY(0); }
  }

  .history-dropdown { position: relative; flex-shrink: 0; }
  .mic-btn { max-width: 180px; }
  .mic-btn span { overflow: hidden; white-space: nowrap; }
  .mic-menu { min-width: 200px; max-width: 280px; max-height: 200px; z-index: 10; }
  .mic-menu.open-up { top: auto; bottom: calc(100% + 4px); }
  @media (max-width: 600px) {
    .history-dropdown .mic-menu { left: 0; right: auto; }
  }
  .row-actions { display: flex; align-items: center; gap: 12px; flex-shrink: 0; }
  .cache-status { font-variant-numeric: tabular-nums; }
  .cache-note { display: block; margin-top: 2px; }
</style>
