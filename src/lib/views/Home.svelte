<script module lang="ts">
  import { listen as listenWhileUnmounted } from '../tauri';
  import type { Entry as CachedEntry, Stats as CachedStats } from './home/helpers';

  // The last unfiltered first page and stats, kept in memory so returning to Home paints the
  // previous content at once instead of flashing the loading state while the refresh runs.
  let homeCache: { recents: CachedEntry[]; stats: CachedStats; hasMore: boolean } | null = null;
  let pruneWatched = false;

  // One offer on Home at a time. The one for a second device waits for the next start once context
  // groups were offered. An offer still open then is remembered, so Home does not swap the two.
  const GROUPS_OFFER_KEY = 'verenu-home-groups';
  let offeredGroups = false;
  let groupsOpen = false;
  try { offeredGroups = groupsOpen = localStorage.getItem(GROUPS_OFFER_KEY) === 'open'; } catch { /* Then the two swap once. */ }

  /** Deleting history elsewhere must also drop the remembered rows, even while Home is not mounted. */
  function watchHistoryPruned() {
    if (pruneWatched) return;
    pruneWatched = true;
    listenWhileUnmounted('verenu:history-pruned', () => { homeCache = null; }).catch(() => { pruneWatched = false; });
  }
</script>

<script lang="ts">
  import { formatIpcError } from '../errors';
  import { onDestroy, onMount, tick } from 'svelte';
  import { invoke, getVersion, listen, emit } from '../tauri';
  import { appStore } from '../stores';
  import { installAvailableUpdate } from '../updateActions';
  import { updateCardOpen } from '../updateFlow.svelte';
  import { saveSetting } from '../settings';
  import { formatKeyLabel, defaultHotkey, isAndroid } from '../platform';
  import { HISTORY_PAGE_SIZE, type Entry, type Stats } from './home/helpers';
  import { forgetInsights } from './insights/session.svelte';
  import { applyHistoryPage, HISTORY_MAX_RETAINED } from './home/historyCache';
  import HomeHero from './home/HomeHero.svelte';
  import AddDeviceDialog from '../devices/AddDeviceDialog.svelte';
  import FirstDictation from './home/FirstDictation.svelte';
  import UpdateBanner from './home/UpdateBanner.svelte';
  import GroupSuggestion from './home/GroupSuggestion.svelte';
  import HiddenPillBanner from './home/HiddenPillBanner.svelte';
  import ProviderStatusBanner from './home/ProviderStatusBanner.svelte';
  import GlobalMessageBanner from './home/GlobalMessageBanner.svelte';
  import HistoryList from './home/HistoryList.svelte';
  import DictationLogDialog from './home/DictationLogDialog.svelte';
  import BenchmarkCaseDialog from '../components/developer/BenchmarkCaseDialog.svelte';
  import type { BenchmarkCandidate } from '../cleanupBenchmark';
  import { parseDictationLog, type DictationLog } from './home/dictationLog';
  import StatsCard from './home/StatsCard.svelte';
  import { createLatestGate, createLatestRefresher } from './home/latestRequest';
  import { createLoadSequencer } from './home/loadSequencer';
  import { loadHotkey, hotkeyCodes } from '../hotkey.svelte';
  import { listenForSyncCompletion } from '../syncStore.svelte';
  import { desktopShortcut, type ShortcutStatus } from '../shortcutStatus.svelte';
  import ShortcutRecovery from '../components/ShortcutRecovery.svelte';
  import DictationReadiness from './home/DictationReadiness.svelte';
  import type { InstalledApp } from '../appMappings';
  import { currentTab, phone } from '../phone/phone.svelte';
  import PhoneHome from '../phone/PhoneHome.svelte';

  // Remember whether someone has dictated, so a returning user's first paint has no teaching
  // card that disappears once the readiness check and history arrive.
  const HERO_COMPACT_KEY = 'verenu-home-hero-compact';
  function readHeroMemory(): string | null {
    try { return localStorage.getItem(HERO_COMPACT_KEY); } catch { return null; }
  }

  let hotkey = defaultHotkey;
  let heroSettled = false;
  let setupIncomplete = readHeroMemory() === 'setup';
  let readinessKnown = false;
  let cleanupReady = false;
  let dictationShortcut: ShortcutStatus | undefined;
  $: keyLabels = hotkey.filter(Boolean).map(formatKeyLabel);
  $: shortcutUnavailable = dictationShortcut?.active === null;
  $: hasDictated = stats.total_words > 0 || recents.length > 0;
  // Someone new keeps the teaching card for the whole visit in which they first dictate.
  let teaching = false;
  $: if (heroSettled && readinessKnown && !hasDictated) teaching = true;
  $: showLesson = !setupIncomplete && !shortcutUnavailable &&
    (teaching || (!heroSettled && readHeroMemory() === '0'));
  $: showHint = !setupIncomplete && !shortcutUnavailable && !showLesson;
  $: if (heroSettled && readinessKnown) {
    try { localStorage.setItem(HERO_COMPACT_KEY, setupIncomplete ? 'setup' : hasDictated ? '1' : '0'); } catch {}
  }

  $: offerable = showHint && !groupsOffered && (heroSettled ? readinessKnown && hasDictated : readHeroMemory() === '1');
  let addingDevice = false;

  function refreshShortcut(status = desktopShortcut('dictation')) {
    dictationShortcut = status;
    hotkey = status?.active === null ? ['Unavailable'] : hotkeyCodes();
  }

  let copiedId: number | null = null;
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;
  let currentVersion = '';
  let failedEntry: { created_at: string } | null = null;
  let retrying = false;
  let failedTimer: ReturnType<typeof setTimeout> | null = null;
  let cancelledEntry: { created_at: string; kind: 'cancelled' | 'interrupted' } | null = null;
  let resumingCancelled = false;
  let cancelledTimer: ReturnType<typeof setTimeout> | null = null;

  // Each visit takes the remembered page and leaves nothing behind, so rows deleted or
  // filtered during this visit cannot be repainted by a later one unless it re-remembers them.
  const restored = homeCache;
  homeCache = null;
  let recents: Entry[] = restored?.recents ?? [];
  let stats: Stats = restored?.stats ?? { total_words: 0, avg_wpm: 0, day_streak: 0 };
  let statsLoaded = restored !== null;
  let unfilteredPageCurrent = false;
  let loading = restored === null;
  let historyError = '';
  let loadingMore = false;
  let hasMoreHistory = restored?.hasMore ?? false;
  let historyCursor: number | null = recents.length > 0 ? recents[recents.length - 1].id : null;
  let historyOffset = recents.length;

  let search = '';
  let debouncedSearch = '';
  let appFilter: string | null = null;
  let apps: string[] = [];
  let installedApps: InstalledApp[] = [];
  let suggestingGroups = false;
  let groupsOffered = offeredGroups;
  $: rememberGroupsOffer(suggestingGroups);
  $: groupsBlocked = addingDevice || !heroSettled || !readinessKnown || !cleanupReady || shortcutUnavailable
    || Boolean(historyError || failedEntry || cancelledEntry || appStore.recoveryStorageWarning || appStore.globalMessage) || appStore.providerStatusAlerts.length > 0;
  let groupsLooked = false;
  // An offer that was still open takes its place at once, without the shortcut first.
  const groupsWereOpen = groupsOpen;
  $: awaitingGroups = groupsWereOpen && !groupsLooked && (!heroSettled || !readinessKnown || !groupsBlocked);
  function rememberGroupsOffer(showing: boolean) {
    if (showing) groupsOffered = offeredGroups = true;
    // By the time there are groups to offer, the lesson has done its job.
    if (showing) teaching = false;
    if (showing || currentTab() === 'home') groupsOpen = showing;
    try {
      if (showing) localStorage.setItem(GROUPS_OFFER_KEY, 'open');
      // On another tab of the phone the card is only out of sight.
      else if (currentTab() === 'home') localStorage.removeItem(GROUPS_OFFER_KEY);
    } catch { /* As above. */ }
  }
  /** The search and app the rows on screen answer. Empty for the whole history. */
  let resultsFor = '';
  let searchTimer: ReturnType<typeof setTimeout> | null = null;
  // Words this page deleted: already in the figures on screen, and still to come off them.
  let deletedWords = 0;
  let deletedSince = 0;
  const statsGate = createLatestGate();
  const refreshStats = createLatestRefresher(
    () => invoke<Stats>('get_stats'),
    (next) => { stats = next; statsLoaded = true; deletedWords += deletedSince; deletedSince = 0; },
    statsGate,
  );
  const refreshApps = createLatestRefresher(
    () => invoke<string[] | null>('get_history_apps'),
    (list) => { apps = list ?? []; },
  );

  function handleSearchChange(value: string) {
    search = value;
    if (searchTimer) clearTimeout(searchTimer);
    searchTimer = setTimeout(() => {
      searchTimer = null;
      if (debouncedSearch !== value) {
        debouncedSearch = value;
        load(true, false);
      }
    }, 120);
  }

  function handleAppFilterChange(app: string | null) {
    if (appFilter === app) return;
    if (searchTimer) {
      clearTimeout(searchTimer);
      searchTimer = null;
      debouncedSearch = search;
    }
    appFilter = app;
    load(true, false);
  }

  function resetHistoryFilters(): boolean {
    const had = search !== '' || debouncedSearch !== '' || appFilter !== null;
    if (!had) return false;
    search = '';
    debouncedSearch = '';
    appFilter = null;
    if (searchTimer) {
      clearTimeout(searchTimer);
      searchTimer = null;
    }
    return true;
  }

  function clearHistoryFilters() {
    if (resetHistoryFilters()) load(true, false);
  }

  async function retryTranscription() {
    if (retrying) return;
    retrying = true;
    try {
      await invoke('retry_transcription');
    } catch (err) {
      console.error('Retry failed:', err);
      void emit('verenu:error', formatIpcError(err, 'Could not retry this dictation'));
    } finally {
      retrying = false;
    }
  }

  function clearCancelledEntry() {
    cancelledEntry = null;
    if (cancelledTimer) {
      clearTimeout(cancelledTimer);
      cancelledTimer = null;
    }
  }

  async function continueCancelled() {
    if (resumingCancelled) return;
    resumingCancelled = true;
    try {
      await invoke('resume_cancelled_capture');
      clearCancelledEntry();
    } catch (err) {
      console.error('Resume cancelled capture failed:', err);
      void emit('verenu:error', formatIpcError(err, 'Could not resume this recording'));
    } finally {
      resumingCancelled = false;
    }
  }

  async function dismissCancelled() {
    clearCancelledEntry();
    try {
      await invoke('dismiss_cancelled_capture');
    } catch {}
  }

  async function copyText(entry: Entry) {
    try {
      await navigator.clipboard.writeText(entry.clean_text);
      clearTimeout(copiedTimer);
      // Copying the same one again plays the answer again.
      if (copiedId === entry.id) { copiedId = null; await tick(); }
      copiedId = entry.id;
      copiedTimer = setTimeout(() => { copiedId = null; }, 1700);
    } catch (err) {
      void emit('verenu:error', formatIpcError(err, 'Could not copy this dictation to the clipboard'));
    }
  }

  let logEntry: Entry | null = null;
  let logData: DictationLog | null = null;
  let logLoading = false;
  let logError = '';
  let logSeq = 0;

  async function viewLogs(entry: Entry) {
    const seq = ++logSeq;
    logEntry = entry;
    logData = null;
    logError = '';
    logLoading = true;
    try {
      const raw = await invoke<unknown>('get_dictation_log', { id: entry.id });
      if (seq !== logSeq) return;
      logData = parseDictationLog(raw);
    } catch (err) {
      if (seq !== logSeq) return;
      logError = formatIpcError(err, 'Could not load the log for this dictation');
    } finally {
      if (seq === logSeq) logLoading = false;
    }
  }

  function closeLogs() {
    logSeq++;
    logEntry = null;
  }

  let benchmarkCase: BenchmarkCandidate | null = null;

  async function flagCleanup(entry: Entry) {
    try {
      const found = await invoke<BenchmarkCandidate | null>('get_benchmark_candidate', { historyId: entry.id });
      if (!found) {
        void emit('verenu:error', 'This dictation is not in the archive. Turn on Keep every dictation in Developer Settings, or import your history there.');
        return;
      }
      closeLogs();
      benchmarkCase = found;
    } catch (err) {
      void emit('verenu:error', formatIpcError(err, 'Could not open this dictation for the benchmark'));
    }
  }

  async function copyLogDetails(details: string) {
    try {
      await navigator.clipboard.writeText(details);
    } catch (err) {
      void emit('verenu:error', formatIpcError(err, 'Could not copy the log details'));
    }
  }

  async function deleteEntry(entry: Entry) {
    try {
      await invoke('delete_history_entry', { id: entry.id });
      // Home may have been left while the delete was in flight, after remembering this row.
      if (homeCache) homeCache = { ...homeCache, recents: homeCache.recents.filter((item) => item.id !== entry.id) };
      forgetInsights();
      recents = recents.filter((item) => item.id !== entry.id);
      // The next page starts after the last row that is still there.
      if (historyCursor === entry.id) historyCursor = recents[recents.length - 1]?.id ?? null;
      historyOffset = Math.max(0, historyOffset - 1);
      // A get_recent issued before the delete may still be in flight and would restore the row.
      const interrupted = sequencer.interrupt();
      if (interrupted?.reset) void load(true);
      if (logEntry?.id === entry.id) closeLogs();
      deletedSince += entry.words;
      void refreshStats();
      void refreshApps();
    } catch (err) {
      void emit('verenu:error', formatIpcError(err, 'Could not delete this dictation'));
    }
  }

  const sequencer = createLoadSequencer({
    fetchPage: async (reset) => {
      const nextOffset = reset ? 0 : historyOffset;
      const nextCursor = reset ? null : historyCursor;
      const page = await invoke<Entry[]>('get_recent', {
        limit: HISTORY_PAGE_SIZE,
        offset: nextOffset,
        beforeId: nextCursor ?? undefined,
        search: debouncedSearch.trim() || undefined,
        appName: appFilter ?? undefined,
      });
      return { page: page ?? [], nextOffset };
    },
    refreshStats,
    onSuccess: ({ page, nextOffset }, reset) => {
      const cached = applyHistoryPage(recents, page, nextOffset, reset);
      recents = cached.entries;
      historyOffset = cached.nextOffset;
      if (page.length > 0) historyCursor = page[page.length - 1].id;
      else if (reset) historyCursor = null;
      if (reset) {
        historyError = '';
        unfilteredPageCurrent = !debouncedSearch.trim() && !appFilter;
        resultsFor = unfilteredPageCurrent ? '' : JSON.stringify([debouncedSearch.trim(), appFilter]);
      }
      hasMoreHistory = cached.hasMore;
    },
    onFailure: (err, reset) => {
      console.error('Home load failed:', err);
      if (reset) {
        historyError = formatIpcError(err, 'Could not load your dictation history');
        recents = [];
        historyOffset = 0;
        historyCursor = null;
        hasMoreHistory = false;
      }
    },
    onSettled: (reset) => {
      if (reset) {
        loading = false;
        heroSettled = true;
      }
    },
  });

  watchHistoryPruned();
  onDestroy(() => {
    if (!unfilteredPageCurrent || historyError || !statsLoaded) return;
    homeCache = { recents: recents.slice(0, HISTORY_PAGE_SIZE), stats, hasMore: hasMoreHistory || recents.length > HISTORY_PAGE_SIZE };
  });

  function load(reset = true, withStats = false) {
    // Rows on screen may predate this request (a cleared filter, a prune), so they are not
    // remembered for the next visit until the replacement page arrives.
    if (reset) unfilteredPageCurrent = false;
    return sequencer.load(reset, withStats);
  }

  async function loadOlder() {
    if (loadingMore || !hasMoreHistory) return;
    loadingMore = true;
    try {
      await load(false);
    } finally {
      loadingMore = false;
    }
  }

  async function handleInstall() {
    try {
      await installAvailableUpdate();
    } catch (e) {
      console.error('Install failed:', e);
      // On a computer the update card says what went wrong.
      if (isAndroid) void emit('verenu:error', appStore.updateInstallError || formatIpcError(e, 'Could not install the update'));
    }
  }

  async function dismissUpdate() {
    const update = appStore.updateInfo;
    if (!update || appStore.updateInstalling || appStore.updateInstalled) return;
    try {
      await saveSetting('update_dismissed_version', update.version);
    } catch {}
    if (appStore.updateInstalling || appStore.updateInstalled || appStore.updateInfo !== update) return;
    appStore.updateInfo = null;
  }

  onMount(() => {
    invoke<InstalledApp[]>('get_installed_apps')
      .then(list => { installedApps = list ?? []; })
      .catch(() => { installedApps = []; });
    getVersion().then(v => currentVersion = v);
    void refreshApps();
    loadHotkey()
      .then(() => {
        refreshShortcut();
      })
      .catch(() => {});
    load(true, true);
    invoke<{ created_at: string; kind: string } | null>('get_cancelled_capture')
      .then((pending) => {
        if (!pending) return;
        cancelledEntry = {
          created_at: pending.created_at,
          kind: pending.kind === 'interrupted' ? 'interrupted' : 'cancelled',
        };
        if (cancelledTimer) clearTimeout(cancelledTimer);
        cancelledTimer = setTimeout(() => {
          cancelledEntry = null;
          cancelledTimer = null;
        }, 10 * 60 * 1000);
      })
      .catch(() => {});

    let mounted = true;
    const unlisteners: (() => void)[] = [];

    function trackListener(promise: Promise<() => void>) {
      promise
        .then((cleanup) => {
          if (!mounted) {
            cleanup();
            return;
          }
          unlisteners.push(cleanup);
        })
        .catch(() => {});
    }

    trackListener(listen<ShortcutStatus[]>('verenu:shortcuts-changed', (event) => {
      const dictation = event.payload.find((item) => item.id === 'dictation');
      if (dictation) {
        dictationShortcut = dictation;
        hotkey = dictation.active === null ? ['Unavailable'] : dictation.codes;
      }
    }));
    trackListener(listen<string[]>('verenu:hotkey-changed', (event) => {
      if (dictationShortcut?.active !== null) hotkey = event.payload;
    }));
    trackListener(listen('verenu:transcribed', () => {
      failedEntry = null;
      if (failedTimer) { clearTimeout(failedTimer); failedTimer = null; }
      load(true, true);
    }));

    trackListener(listen<Entry>('verenu:history-updated', (ev) => {
      failedEntry = null;
      if (failedTimer) { clearTimeout(failedTimer); failedTimer = null; }
      recents = [ev.payload, ...recents.filter((entry) => entry.id !== ev.payload.id)].slice(0, HISTORY_MAX_RETAINED);
      void refreshStats();
    }));

    trackListener(listen('verenu:history-pruned', () => load(true, true)));
    trackListener(listenForSyncCompletion(() => {
      load(true, true);
      void refreshApps();
    }));

    trackListener(listen<string>('verenu:pipeline-failed', (ev) => {
      failedEntry = { created_at: ev.payload };
      if (failedTimer) clearTimeout(failedTimer);
      failedTimer = setTimeout(() => {
        failedEntry = null;
        failedTimer = null;
      }, 10 * 60 * 1000);
    }));

    trackListener(listen<{ created_at: string; kind?: string }>('verenu:cancelled-capture', (ev) => {
      cancelledEntry = {
        created_at: ev.payload.created_at,
        kind: ev.payload.kind === 'interrupted' ? 'interrupted' : 'cancelled',
      };
      if (cancelledTimer) clearTimeout(cancelledTimer);
      cancelledTimer = setTimeout(() => {
        cancelledEntry = null;
        cancelledTimer = null;
      }, 10 * 60 * 1000);
    }));

    trackListener(listen('verenu:cancelled-capture-cleared', () => {
      clearCancelledEntry();
    }));

    return () => {
      mounted = false;
      while (unlisteners.length > 0) {
        unlisteners.pop()?.();
      }
      if (failedTimer) {
        clearTimeout(failedTimer);
        failedTimer = null;
      }
      if (cancelledTimer) {
        clearTimeout(cancelledTimer);
        cancelledTimer = null;
      }
      if (searchTimer) {
        clearTimeout(searchTimer);
        searchTimer = null;
      }
    };
  });

  $: if (appStore.settingsOpen && !phone.on) {
    if (resetHistoryFilters()) load(true, false);
  }
</script>

{#snippet notices()}
  <ShortcutRecovery />
  <DictationReadiness suspended={shortcutUnavailable} onchange={(blocked, incomplete) => { setupIncomplete = blocked; cleanupReady = !incomplete; readinessKnown = true; }} />
  {#if isAndroid}<HiddenPillBanner />{/if}
  {#if appStore.recoveryStorageWarning}
    <GlobalMessageBanner severity="warning" title="Your drive is full" message="Free some space so Verenu can keep working properly." />
  {/if}
  {#if appStore.globalMessage}
    <GlobalMessageBanner message={appStore.globalMessage.message} />
  {/if}
  {#if appStore.providerStatusAlerts.length > 0}
    <ProviderStatusBanner alerts={appStore.providerStatusAlerts} />
  {:else if appStore.updateInfo && (isAndroid || !updateCardOpen())}
    <UpdateBanner
      {currentVersion}
      updateInfo={appStore.updateInfo}
      installing={appStore.updateInstalling}
      onInstall={handleInstall}
      onDismiss={dismissUpdate}
    />
  {/if}
  {#if showLesson}<FirstDictation {keyLabels} android={isAndroid} done={hasDictated} />{/if}
  {#if phone.on}{@render groupsOffer()}{/if}
  {#if phone.on && showHint}<HomeHero {keyLabels} {offerable} onadd={() => (addingDevice = true)} />{/if}
{/snippet}

{#snippet groupsOffer()}<GroupSuggestion bind:showing={suggestingGroups} bind:looked={groupsLooked} blocked={groupsBlocked} />{/snippet}

{#if phone.on}
  <PhoneHome {recents} {stats} {statsLoaded} {deletedWords} {failedEntry} {cancelledEntry} {loading} {historyError} {hasMoreHistory} {loadingMore} {retrying}
    {resumingCancelled} {copiedId} {apps} {installedApps} {appFilter} {notices}
    onRetryHistory={() => load()} onAppFilterChange={handleAppFilterChange} onRetry={retryTranscription} onContinueCancelled={continueCancelled}
    onDismissCancelled={dismissCancelled} onLoadOlder={loadOlder} onCopy={copyText} onViewLogs={viewLogs} onDelete={deleteEntry} />
{:else}
<div class="content-inner">
  <header class="ui-page-head home-head">
    <h1 class="ui-page-title page-h">Welcome back</h1>
    <!-- Three zeros tell someone new nothing. -->
    {#if !statsLoaded || stats.total_words > 0}
      <div class="stat-stack" class:pending={!statsLoaded}>
        <StatsCard {stats} loaded={statsLoaded} deleted={deletedWords} />
      </div>
    {/if}
  </header>

  <HomeHero {keyLabels} {offerable} shortcut={showHint && !suggestingGroups && !awaitingGroups} groups={groupsOffer} onadd={() => (addingDevice = true)} />

  <!-- What stops dictation comes first, then news. -->
  <div class="home-notices">{@render notices()}</div>

  <HistoryList
    {recents}
    {failedEntry}
    {cancelledEntry}
    {loading}
    {historyError}
    onRetryHistory={() => load()}
    {hasMoreHistory}
    {loadingMore}
    {retrying}
    {resumingCancelled}
    {copiedId}
    {search}
    {apps}
    {installedApps}
    {appFilter}
    {resultsFor}
    onSearchChange={handleSearchChange}
    onAppFilterChange={handleAppFilterChange}
    onClearFilters={clearHistoryFilters}
    onRetry={retryTranscription}
    onContinueCancelled={continueCancelled}
    onDismissCancelled={dismissCancelled}
    onLoadOlder={loadOlder}
    onCopy={copyText}
    onViewLogs={viewLogs}
    onDelete={deleteEntry}
  />
</div>
{/if}

{#if logEntry}
  <DictationLogDialog
    entry={logEntry}
    log={logData}
    loading={logLoading}
    error={logError}
    devMode={appStore.devModeEnabled}
    onclose={closeLogs}
    oncopy={copyLogDetails}
    onflag={flagCleanup}
  />
{/if}

{#if addingDevice}<AddDeviceDialog onclose={() => (addingDevice = false)} />{/if}

{#if benchmarkCase}
  <BenchmarkCaseDialog candidate={benchmarkCase} onclose={() => (benchmarkCase = null)} onsaved={() => (benchmarkCase = null)} />
{/if}

<style>
  .content-inner {
    /* One reading column. Wider rows push history text past a comfortable line length. */
    width: min(100%, var(--page-column));
    margin-inline: auto;
    padding: var(--page-pad-y) var(--page-pad-x) 36px;
    min-width: 0;
  }

  /* Stats stay invisible until the first read so the header never shows zeros that then change width. */
  .stat-stack { flex: none; transition: opacity var(--ui-duration-base) var(--ui-ease-out); }
  .stat-stack.pending { opacity: 0; }

  /* Over the padding of the sticky heading below, which reaches up to here. */
  .home-head, .content-inner > :global(.home-hero), .home-notices { position: relative; z-index: 7; }

  .home-notices { display: flex; flex-direction: column; gap: 8px; }
  .home-notices:global(:has(> *)) { margin-bottom: 24px; }
  .home-notices :global(.shortcut-recovery) { margin-bottom: 0; }

  @media (max-width: 720px) {
    .home-head { align-items: flex-start; flex-direction: column; gap: 20px; }
  }
</style>
