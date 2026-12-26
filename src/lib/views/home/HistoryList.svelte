<script lang="ts">
  import ConsentHint from '../../legal/ConsentHint.svelte';
  import { consentBlocked, requireConsent } from '../../legal/consentStore.svelte';
  import { onMount, tick } from 'svelte';
  import { fly } from 'svelte/transition';
  import { expoOut } from 'svelte/easing';
  import { appStore } from '../../stores';
  import { motionMs } from '../../motion';
  import { feedbackUrl } from '../../feedback';
  import { openExternal } from '../../openExternal';
  import { fmtDuration } from '../insights/helpers';
  import HistoryToolbar from './HistoryToolbar.svelte';
  import HistoryRowMenu from './HistoryRowMenu.svelte';
  import { virtualWindowUnchanged } from './virtualWindow';
  import type { InstalledApp } from '../../appMappings';
  import { fmtDate, fmtTime, formatAppLabel, localDayKey, type Entry, type RenderItem } from './helpers';

  export let recents: Entry[];
  export let failedEntry: { created_at: string } | null;
  export let cancelledEntry: { created_at: string; kind?: 'cancelled' | 'interrupted' } | null;
  export let loading: boolean;
  export let historyError = '';
  export let onRetryHistory: () => void = () => {};
  export let hasMoreHistory: boolean;
  export let loadingMore: boolean;
  export let retrying: boolean;
  export let resumingCancelled: boolean;
  export let copiedId: number | null;
  export let keyLabels: string[];
  export let android = false;
  export let shortcutUnavailable = false;
  export let setupIncomplete = false;
  export let search = '';
  export let apps: string[] = [];
  export let installedApps: InstalledApp[] = [];
  export let appFilter: string | null = null;
  export let onSearchChange: (value: string) => void = () => {};
  export let onAppFilterChange: (app: string | null) => void = () => {};
  export let onClearFilters: () => void = () => {};
  export let onRetry: () => void;
  export let onContinueCancelled: () => void;
  export let onDismissCancelled: () => void;
  export let onLoadOlder: () => void;
  export let onCopy: (entry: Entry) => void;
  export let onViewLogs: (entry: Entry) => void = () => {};
  export let onDelete: (entry: Entry) => void = () => {};

  $: hasBanner = !!failedEntry || !!cancelledEntry;
  $: filtersActive = search.trim().length > 0 || appFilter !== null;
  $: firstLabel = recents.length > 0 ? fmtDate(recents[0].created_at) : '';

  // Built on click: the app version loads after this list first renders.
  function reportFailure() {
    const url = feedbackUrl(appStore.appVersion);
    if (url) void openExternal(url);
  }

  function durationText(entry: Entry): string {
    if (
      typeof entry.duration_ms === 'number' &&
      Number.isFinite(entry.duration_ms) &&
      entry.duration_ms >= 0
    ) {
      return fmtDuration(entry.duration_ms);
    }
    return '';
  }

  const APP_LABEL_MAX_CHARS = 40;

  function capAppLabel(appName: string, inventory: InstalledApp[]): string {
    const label = formatAppLabel(appName, inventory);
    return label.length > APP_LABEL_MAX_CHARS
      ? `${label.slice(0, APP_LABEL_MAX_CHARS - 1)}…`
      : label;
  }

  function rowMeta(entry: Entry, inventory: InstalledApp[]): string {
    const parts: string[] = [];
    if (entry.app_name) parts.push(formatAppLabel(entry.app_name, inventory));
    if (entry.website_domain) parts.push(entry.website_domain);
    const duration = durationText(entry);
    if (duration) parts.push(duration);
    return parts.join(' · ');
  }

  let flatItems: RenderItem[] = [];
  $: {
    const seenHeaders = new Set<string>();
    const dateCache = new Map<string, string>();
    flatItems = recents.reduce<RenderItem[]>((acc, entry) => {
      const dayKey = localDayKey(entry.created_at);
      let label = dateCache.get(dayKey);
      if (!label) {
        label = fmtDate(entry.created_at);
        dateCache.set(dayKey, label);
      }
      if (!seenHeaders.has(dayKey)) {
        seenHeaders.add(dayKey);
        const isFirstHeader = acc.length === 0;
        if (!(hasBanner ? label === 'Today' : isFirstHeader)) {
          acc.push({ type: 'header', label, key: `header-${dayKey}` });
        }
      }
      acc.push({ type: 'row', entry, key: `row-${entry.id}` });
      return acc;
    }, []);

    const keys = new Set(flatItems.map(item => item.key));
    for (const key of Object.keys(cachedHeights)) {
      if (!keys.has(key)) {
        delete cachedHeights[key];
      }
    }
    for (const key of Object.keys(stackedMeta)) {
      if (!keys.has(key)) {
        delete stackedMeta[key];
      }
    }
  }

  const DEFAULT_HEADER_HEIGHT = 38;
  const DEFAULT_ROW_HEIGHT = 74;
  let stackedMeta: Record<string, boolean> = {};

  function measureStacked(node: HTMLElement, key: string) {
    const metaEl = node.querySelector<HTMLElement>('.day-meta-left');
    if (!metaEl) return;
    if (node.matches(':hover, :focus-within')) return;
    const fits = metaEl.getBoundingClientRect().bottom <= node.getBoundingClientRect().bottom + 1;
    if (stackedMeta[key] !== fits) {
      stackedMeta = { ...stackedMeta, [key]: fits };
    }
  }

  function isInteractiveRow(node: HTMLElement): boolean {
    return node.matches(':hover, :focus-within');
  }

  let container: HTMLElement | null = null;
  let listContainer: HTMLElement | null = null;
  let cachedHeights: Record<string, number> = {};

  let visibleItems: { item: RenderItem; index: number }[] = [];
  let topSpacerHeight = 0;
  let bottomSpacerHeight = 0;

  let tops: number[] = [];
  let totalHeight = 0;

  let listOffset = 0;
  let lastStart = -1;
  let lastEnd = -1;
  let lastItems: RenderItem[] | null = null;
  let lastTotalHeight = -1;

  function updateListOffset() {
    if (!container || !listContainer) return;
    const listRect = listContainer.getBoundingClientRect();
    if (container === document.documentElement) {
      listOffset = listRect.top + window.scrollY;
    } else {
      const containerRect = container.getBoundingClientRect();
      listOffset = listRect.top - containerRect.top + container.scrollTop;
    }
  }

  function updateLayout() {
    tops = [];
    let currentTop = 0;
    for (let i = 0; i < flatItems.length; i++) {
      tops.push(currentTop);
      const item = flatItems[i];
      const h = cachedHeights[item.key] || (item.type === 'header' ? DEFAULT_HEADER_HEIGHT : DEFAULT_ROW_HEIGHT);
      currentTop += h;
    }
    totalHeight = currentTop;
    updateListOffset();
  }

  function updateVirtualList() {
    if (!container || flatItems.length === 0 || tops.length !== flatItems.length) {
      visibleItems = [];
      topSpacerHeight = 0;
      bottomSpacerHeight = 0;
      lastStart = -1;
      lastEnd = -1;
      lastItems = null;
      return;
    }
    const scrollTop = container === document.documentElement ? window.scrollY : container.scrollTop;
    const clientHeight = container === document.documentElement ? window.innerHeight : container.clientHeight;

    const relativeScrollTop = Math.max(0, scrollTop - listOffset);
    const buffer = 400;
    const startY = Math.max(0, relativeScrollTop - buffer);
    const endY = relativeScrollTop + clientHeight + buffer;

    let start = flatItems.length;
    let end = flatItems.length;

    let low = 0;
    let high = flatItems.length - 1;
    while (low <= high) {
      const mid = (low + high) >> 1;
      const top = tops[mid];
      const h = cachedHeights[flatItems[mid].key] || (flatItems[mid].type === 'header' ? DEFAULT_HEADER_HEIGHT : DEFAULT_ROW_HEIGHT);
      if (top + h >= startY) {
        start = mid;
        high = mid - 1;
      } else {
        low = mid + 1;
      }
    }

    low = start;
    high = flatItems.length - 1;
    while (low <= high) {
      const mid = (low + high) >> 1;
      if (tops[mid] > endY) {
        end = mid;
        high = mid - 1;
      } else {
        low = mid + 1;
      }
    }

    start = Math.max(0, Math.min(start, flatItems.length));
    end = Math.max(start, Math.min(end, flatItems.length));

    const prevWindow = { start: lastStart, end: lastEnd, items: lastItems, totalHeight: lastTotalHeight };
    const nextWindow = { start, end, items: flatItems, totalHeight };
    if (virtualWindowUnchanged(prevWindow, nextWindow)) {
      return;
    }
    lastStart = start;
    lastEnd = end;
    lastItems = flatItems;
    lastTotalHeight = totalHeight;

    visibleItems = flatItems.slice(start, end).map((item, idx) => ({
      item,
      index: start + idx
    }));

    topSpacerHeight = start < flatItems.length ? (tops[start] || 0) : totalHeight;
    bottomSpacerHeight = totalHeight - (end < flatItems.length ? tops[end] : totalHeight);
  }

  $: {
    flatItems;
    container;
    listContainer;
    appStore.updateInfo;
    filtersActive;
    failedEntry;
    cancelledEntry;
    updateLayout();
    updateVirtualList();
    tick().then(() => {
      const oldOffset = listOffset;
      updateListOffset();
      if (listOffset !== oldOffset) {
        updateVirtualList();
      }
    });
  }

  function handleScroll(event?: Event) {
    if (event?.type === 'resize') {
      updateListOffset();
    }
    updateVirtualList();
  }

  const nodeKeys = new WeakMap<HTMLElement, string>();
  const sharedObserver = new ResizeObserver((entries) => {
    let changed = false;
    for (const entry of entries) {
      const node = entry.target as HTMLElement;
      const key = nodeKeys.get(node);
      if (key && !isInteractiveRow(node)) {
        const height = Math.round(
          entry.borderBoxSize?.[0]?.blockSize ?? node.getBoundingClientRect().height
        );
        if (height > 0 && cachedHeights[key] !== height) {
          cachedHeights[key] = height;
          changed = true;
        }
        measureStacked(node, key);
      }
    }
    if (changed) {
      updateLayout();
      updateVirtualList();
    }
  });

  function measureItem(node: HTMLElement, key: string) {
    nodeKeys.set(node, key);
    sharedObserver.observe(node);
    measureStacked(node, key);

    return {
      update(newKey: string) {
        nodeKeys.delete(node);
        nodeKeys.set(node, newKey);
        const height = Math.round(node.getBoundingClientRect().height);
        if (height > 0 && cachedHeights[newKey] !== height) {
          if (!isInteractiveRow(node)) {
            cachedHeights[newKey] = height;
            updateLayout();
            updateVirtualList();
          }
        }
        measureStacked(node, newKey);
      },
      destroy() {
        sharedObserver.unobserve(node);
        nodeKeys.delete(node);
      }
    };
  }

  onMount(() => {
    container = document.querySelector('.content') || document.documentElement;
    const scrollTarget = container === document.documentElement ? window : container;
    scrollTarget.addEventListener('scroll', handleScroll, { passive: true });
    window.addEventListener('resize', handleScroll, { passive: true });

    return () => {
      if (container) {
        const target = container === document.documentElement ? window : container;
        target.removeEventListener('scroll', handleScroll);
        container = null;
      }
      listContainer = null;
      window.removeEventListener('resize', handleScroll);
      sharedObserver.disconnect();
    };
  });
</script>

{#if loading}
  <div class="empty-state loading-state" role="status" aria-live="polite">
    <p class="empty-h">Loading history…</p>
    <p class="empty-sub">Fetching your recent dictations.</p>
  </div>
{:else}
  {#if historyError}
    <div class="empty-state" role="alert">
      <p class="empty-h">History could not be loaded</p>
      <p class="empty-sub">{historyError}</p>
      <button class="btn-ghost btn-compact" onclick={onRetryHistory}>Retry</button>
    </div>
  {:else}
  {#if hasBanner}
    <div class="day-head day-head-row">
      <span>Today</span>
      <HistoryToolbar {search} {apps} {installedApps} {appFilter} {onSearchChange} {onAppFilterChange} {onClearFilters} />
    </div>
    <div class="day-table">
      {#if cancelledEntry}
        <div
          class="day-row banner-row"
          transition:fly={{ y: -10, duration: motionMs(400), easing: expoOut }}
        >
          <div class="day-time">{fmtTime(cancelledEntry.created_at)}</div>
          <div class="day-text error-msg">
            {cancelledEntry.kind === 'interrupted'
              ? 'A dictation was interrupted — pick it back up?'
              : 'You cancelled a recording — pick it back up?'}
          </div>
          <div class="row-actions">
            <button
              class="retry-btn"
              onclick={onContinueCancelled}
              disabled={resumingCancelled}
            >
              {resumingCancelled ? '…' : 'Continue'}
            </button>
            <button
              class="dismiss-btn"
              onclick={onDismissCancelled}
              disabled={resumingCancelled}
              title="Discard"
              aria-label="Discard"
            >
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round">
                <path d="M6 6l12 12M6 18 18 6"/>
              </svg>
            </button>
          </div>
        </div>
      {/if}
      {#if failedEntry}
        <div
          class="day-row banner-row failed-row"
          transition:fly={{ y: -10, duration: motionMs(400), easing: expoOut }}
        >
          <div class="day-time">{fmtTime(failedEntry.created_at)}</div>
          <div class="day-text error-msg">Your last dictation could not be transcribed. Retry to use the same recording.<ConsentHint feature="Retrying with a cloud provider" thenEnable={onRetry} /></div>
          <div class="row-actions">
            {#if feedbackUrl(appStore.appVersion)}
              <button
                class="report-btn"
                onclick={reportFailure}
                title="Report this problem in your browser"
                aria-label="Report this problem"
              >
                Report
              </button>
            {/if}
            <button
              class="retry-btn"
              class:consent-dim={consentBlocked()}
              aria-disabled={consentBlocked() || undefined}
              onclick={() => requireConsent(onRetry)}
              disabled={retrying}
            >
              {retrying ? '…' : 'Retry'}
            </button>
          </div>
        </div>
      {/if}
    </div>
  {/if}

  {#if recents.length === 0 && !hasBanner}
    {#if filtersActive}
      <div class="day-head day-head-row">
        <span></span>
        <HistoryToolbar {search} {apps} {installedApps} {appFilter} {onSearchChange} {onAppFilterChange} {onClearFilters} />
      </div>
    {/if}
    {#if filtersActive}
      <div class="empty-state">
        <p class="empty-h">No matches</p>
        <p class="empty-sub">Nothing matches your current search and filters.</p>
        <button class="btn-ghost" onclick={onClearFilters}>Clear filters</button>
      </div>
    {:else}
      <div class="empty-state">
        <p class="empty-h">No dictations yet</p>
        {#if android}
          <p class="empty-sub">Open a text field and tap the Verenu pill above your keyboard to start dictating.</p>
        {:else}
          {#if shortcutUnavailable || setupIncomplete}
            <p class="empty-sub">Use the setup actions above before your first dictation.</p>
          {:else}
            <p class="empty-sub">Hold {#each keyLabels as label}<kbd>{label}</kbd>{' '}{/each}to start your first dictation.</p>
          {/if}
        {/if}
      </div>
    {/if}
  {:else}
    {#if !hasBanner}
      <div class="day-head day-head-row">
        <span>{firstLabel}</span>
        <HistoryToolbar {search} {apps} {installedApps} {appFilter} {onSearchChange} {onAppFilterChange} {onClearFilters} />
      </div>
    {/if}
    <div bind:this={listContainer}>
      <div style="height: {topSpacerHeight}px;"></div>
      {#each visibleItems as { item, index } (item.key)}
        {#if item.type === 'header'}
          <div use:measureItem={item.key} class="day-head muted">
            {item.label}
          </div>
        {:else if item.type === 'row'}
          <div use:measureItem={item.key} class="day-row" class:meta-stacked={stackedMeta[item.key]} class:first-in-table={(index === 0 && !hasBanner) || flatItems[index - 1]?.type === 'header'}>
            <div class="day-time">
              {fmtTime(item.entry.created_at)}
              {#if rowMeta(item.entry, installedApps)}
                <div class="day-meta day-meta-left" aria-hidden={!stackedMeta[item.key]}>
                  {#if item.entry.app_name}
                    <div class="day-meta-app">{capAppLabel(item.entry.app_name, installedApps)}</div>
                  {/if}
                  {#if item.entry.website_domain}
                    <div class="day-meta-line">{item.entry.website_domain}</div>
                  {/if}
                  {#if durationText(item.entry)}
                    <div class="day-meta-line">{durationText(item.entry)}</div>
                  {/if}
                </div>
              {/if}
            </div>
            <div class="day-main">
              <div class="day-text">{item.entry.clean_text}</div>
              {#if rowMeta(item.entry, installedApps)}
                <div class="day-meta day-meta-below" aria-hidden={!!stackedMeta[item.key]}>{rowMeta(item.entry, installedApps)}</div>
              {/if}
            </div>
            <HistoryRowMenu
              copied={copiedId === item.entry.id}
              oncopy={() => onCopy(item.entry)}
              onviewlogs={() => onViewLogs(item.entry)}
              ondelete={() => onDelete(item.entry)}
            />
          </div>
        {/if}
      {/each}
      <div style="height: {bottomSpacerHeight}px;"></div>
    </div>
    {#if hasMoreHistory}
      <div class="load-older-wrap">
        <button class="btn-ghost load-older-btn" onclick={onLoadOlder} disabled={loadingMore}>
          {loadingMore ? 'Loading…' : 'Load older'}
        </button>
      </div>
    {/if}
  {/if}
  {/if}
{/if}

<style>
  .consent-dim { opacity: 0.5; }
  .load-older-wrap {
    display: flex;
    justify-content: center;
    padding-top: 12px;
  }

  .day-head {
    font-family: var(--sans);
    font-style: normal;
    font-size: 13px;
    font-weight: 500;
    color: var(--ink-soft);
    margin: 4px 4px 10px;
  }
  .day-head.muted { margin-top: 22px; color: var(--ink-mute); }
  .day-head-row { display: flex; align-items: center; gap: 12px; }
  .day-head-row > span { flex: 0 0 auto; }
  @media (max-width: 560px) {
    .day-head-row:has(:global(.history-search-group.expanded)) { flex-wrap: wrap; }
    .day-head-row:has(:global(.history-search-group.expanded)) :global(.history-toolbar) { flex-basis: 100%; }
  }

  .day-table { border-top: 1px solid var(--line); }

  .day-row {
    display: grid;
    grid-template-columns: 84px 1fr 22px;
    align-items: start;
    padding: 11px 4px;
    border-bottom: 1px solid var(--line);
    gap: 14px;
    cursor: default;
    box-sizing: border-box;
  }
  .day-row:hover { background: var(--control-hover); }

  .day-row.banner-row { grid-template-columns: 84px 1fr auto; }

  .day-time {
    position: relative;
    font-family: var(--mono);
    font-size: 11px;
    color: var(--ink-mute);
    font-variant-numeric: tabular-nums;
    padding-top: 2px;
    font-weight: 500;
  }

  .day-text {
    font-size: 13px;
    line-height: 1.55;
    color: var(--ink-strong);
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .day-main {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .day-meta {
    font-family: var(--sans);
    font-weight: 400;
    font-variant-numeric: normal;
    font-size: 10.5px;
    color: var(--ink-mute);
    letter-spacing: 0.01em;
    opacity: 0;
  }

  .day-meta-line {
    max-width: 84px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .day-meta-app {
    max-width: 84px;
    overflow-wrap: break-word;
    line-height: 1.3;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .day-meta-left {
    position: absolute;
    top: 20px;
    left: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
    transform: translateX(-8px);
    transition:
      opacity var(--ui-duration-fast) var(--ui-ease-out),
      transform var(--ui-duration-fast) var(--ui-ease-out);
  }
  .day-row.meta-stacked:hover .day-meta-left,
  .day-row.meta-stacked:focus-within .day-meta-left {
    opacity: 1;
    transform: translateX(0);
  }

  .day-meta-below {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-height: 0;
    transform: translateX(-8px);
    transition:
      opacity var(--ui-duration-fast) var(--ui-ease-out),
      transform var(--ui-duration-fast) var(--ui-ease-out),
      max-height var(--ui-duration-fast) var(--ui-ease-out);
  }
  .day-row:not(.meta-stacked):hover .day-meta-below,
  .day-row:not(.meta-stacked):focus-within .day-meta-below {
    opacity: 1;
    max-height: 16px;
    transform: translateX(0);
  }

  .error-msg {
    color: var(--ink-mute);
    font-style: italic;
  }

  .retry-btn,
  .report-btn {
    all: unset;
    cursor: pointer;
    font-size: 11px;
    font-weight: 500;
    color: var(--accent);
    padding: 2px 8px;
    border: 1px solid currentColor;
    border-radius: 4px;
    transition: background 0.12s, color 0.12s;
    flex-shrink: 0;
    white-space: nowrap;
    line-height: 1.6;
  }
  .retry-btn:hover:not(:disabled) {
    background: var(--accent);
    color: var(--on-accent);
  }
  .report-btn { color: var(--ink-soft); }
  .report-btn:hover { background: var(--control-active); color: var(--ink-strong); }
  .retry-btn:focus-visible,
  .report-btn:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .retry-btn:disabled {
    opacity: var(--ui-disabled-opacity);
    cursor: not-allowed;
  }

  .row-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }

  .dismiss-btn {
    all: unset;
    cursor: pointer;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 20px;
    height: 20px;
    border-radius: 4px;
    color: var(--ink-mute);
    transition: color 0.12s, background 0.12s;
  }
  .dismiss-btn:hover { color: var(--ink-strong); background: var(--control-active); }
  .dismiss-btn:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .dismiss-btn svg { width: 11px; height: 11px; }

  .empty-state {
    padding: 52px 4px;
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 6px;
  }

  /* History usually loads within a few frames; only a slow load shows the placeholder. */
  .loading-state { animation: history-loading-in var(--ui-duration-base) var(--ui-ease-out) 400ms both; }
  @keyframes history-loading-in { from { opacity: 0; } }

  .empty-h {
    font-family: var(--sans);
    font-style: normal;
    font-size: 15px;
    font-weight: 500;
    color: var(--ink-soft);
    margin: 0;
  }

  .empty-sub {
    font-size: 12.5px;
    color: var(--ink-mute);
    line-height: 1.5;
    margin: 0;
    max-width: 360px;
  }

  @media (max-width: 720px) {
    .day-row {
      grid-template-columns: 68px 1fr auto;
      gap: 10px;
    }
  }

  /* Two actions leave no room for the message beside them on a small window. */
  @media (max-width: 560px) {
    .day-row.failed-row { grid-template-columns: 68px 1fr; }
    .failed-row .row-actions { grid-column: 2; }
  }

  .day-row.first-in-table {
    border-top: 1px solid var(--line);
  }
</style>
