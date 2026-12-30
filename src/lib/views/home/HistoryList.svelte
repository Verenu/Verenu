<script lang="ts">
  import { flushSync, onMount, tick, untrack } from 'svelte';
  import { SvelteSet } from 'svelte/reactivity';
  import { fade, fly } from 'svelte/transition';
  import { appStore } from '../../stores';
  import { MOTION_MS, listItemCollapse, motionMs, motionPx, reducedMotionEnabled, unfold } from '../../motion';
  import { feedbackUrl } from '../../feedback';
  import { openExternal } from '../../openExternal';
  import Callout from '../../components/Callout.svelte';
  import Icon from '../../components/Icon.svelte';
  import AppIcon from '../../components/AppIcon.svelte';
  import CopiedMark from '../../components/CopiedMark.svelte';
  import Highlight from '../../components/Highlight.svelte';
  import { splitText } from '../../searchMatch';
  import SiteIcon from '../../components/SiteIcon.svelte';
  import { fmtDuration } from '../insights/helpers';
  import HistoryToolbar from './HistoryToolbar.svelte';
  import HistoryRowMenu from './HistoryRowMenu.svelte';
  import { lookOf, planMoves, playMoves, type Box, type Look, type Order } from './rearrange';
  import { indexAt, offsets, viewFor, type VirtualView } from './virtualWindow';
  import type { InstalledApp } from '../../appMappings';
  import { appBadges } from '../../appBadges.svelte';
  import { readableAppName } from '../insights/appNames';
  import { fmtTime, historyItems, itemOrder, type Entry, type RenderItem } from './helpers';

  type Props = {
    recents: Entry[];
    failedEntry: { created_at: string } | null;
    cancelledEntry: { created_at: string; kind?: 'cancelled' | 'interrupted' } | null;
    loading: boolean;
    historyError?: string;
    onRetryHistory?: () => void;
    hasMoreHistory: boolean;
    loadingMore: boolean;
    retrying: boolean;
    resumingCancelled: boolean;
    copiedId: number | null;
    search?: string;
    apps?: string[];
    installedApps?: InstalledApp[];
    appFilter?: string | null;
    /** Names the search and app that `recents` answers. Empty for the whole history. It lags behind `search` until the answer is in. */
    resultsFor?: string;
    onSearchChange?: (value: string) => void;
    onAppFilterChange?: (app: string | null) => void;
    onClearFilters?: () => void;
    onRetry: () => void;
    onContinueCancelled: () => void;
    onDismissCancelled: () => void;
    onLoadOlder: () => void;
    onCopy: (entry: Entry) => void;
    onViewLogs?: (entry: Entry) => void;
    onDelete?: (entry: Entry) => void;
  };

  let {
    recents,
    failedEntry,
    cancelledEntry,
    loading,
    historyError = '',
    onRetryHistory = () => {},
    hasMoreHistory,
    loadingMore,
    retrying,
    resumingCancelled,
    copiedId,
    search = '',
    apps = [],
    installedApps = [],
    appFilter = null,
    resultsFor = '',
    onSearchChange = () => {},
    onAppFilterChange = () => {},
    onClearFilters = () => {},
    onRetry,
    onContinueCancelled,
    onDismissCancelled,
    onLoadOlder,
    onCopy,
    onViewLogs = () => {},
    onDelete = () => {},
  }: Props = $props();

  let hadSelection = false;
  const hasSelection = () => !(window.getSelection()?.isCollapsed ?? true);

  /** Clicking a row copies it, unless the click selected text or only cleared a selection. */
  function copyFromRow(entry: Entry, event: MouseEvent) {
    if (hadSelection || hasSelection() || !window.matchMedia('(hover: hover)').matches) return;
    if (event.target instanceof Element && event.target.closest('button, a')) return;
    onCopy(entry);
  }

  const filtersActive = $derived(search.trim().length > 0 || appFilter !== null);
  const items = $derived(historyItems(recents));

  // ---- Rows ----

  /** Text longer than this may need more than the lines a row shows, so it is worth measuring. */
  const MAYBE_LONG = 120;
  const longRows = new SvelteSet<number>();
  const openRows = new SvelteSet<number>();

  const labels = $derived.by(() => {
    const cache = new Map<string, string>();
    const inventory = installedApps;
    void appBadges.names;
    return (app: string) => {
      let label = cache.get(app);
      if (label === undefined) {
        label = readableAppName(app, inventory);
        cache.set(app, label);
      }
      return label;
    };
  });

  function source(entry: Entry): string {
    if (entry.website_domain) return entry.website_domain;
    return entry.app_name ? labels(entry.app_name) : 'Unknown app';
  }

  function details(entry: Entry): string {
    const parts = [entry.app_name ? labels(entry.app_name) : '', entry.website_domain ?? ''];
    if (typeof entry.duration_ms === 'number' && Number.isFinite(entry.duration_ms) && entry.duration_ms >= 0) {
      parts.push(fmtDuration(entry.duration_ms));
    }
    parts.push(`${entry.words} ${entry.words === 1 ? 'word' : 'words'}`);
    return parts.filter(Boolean).join(', ');
  }

  async function toggleOpen(id: number, button: HTMLElement) {
    const text = button.parentElement?.querySelector<HTMLElement>('.day-text');
    const from = text?.offsetHeight ?? 0;
    const closing = openRows.delete(id);
    if (!closing) openRows.add(id);
    await tick();
    // Closing a long entry from its end would leave the reader far below it.
    if (closing) button.closest('.day-row')?.scrollIntoView({ block: 'nearest' });
    if (!text) return;
    // Pressed again halfway: turn around from the height it has now.
    for (const running of text.getAnimations()) running.cancel();
    text.classList.remove('closing');
    const to = text.offsetHeight;
    if (from === to || reducedMotionEnabled()) return;
    // The text keeps its lines until the box has closed over them.
    text.classList.toggle('closing', closing);
    const animation = text.animate([{ height: `${from}px` }, { height: `${to}px` }], { duration: MOTION_MS.panel, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' });
    animation.onfinish = () => text.classList.remove('closing');
  }

  /**
   * Rows come and go while scrolling, which must not animate. Only two things do: a dictation that just
   * arrived makes room for itself, and one that was deleted closes its gap.
   */
  const arrived = new SvelteSet<number>();
  const deleted = new Set<number>();
  let newest: number | null = null;
  $effect.pre(() => {
    const top = recents[0]?.id ?? null;
    untrack(() => {
      if (newest !== null && top !== null && top > newest && !filtersActive) {
        const fresh = recents.filter((entry) => entry.id > newest!);
        // More than a few at once is another device catching up, not someone talking.
        if (fresh.length <= 3) for (const { id } of fresh) { arrived.add(id); setTimeout(() => arrived.delete(id), 1600); }
      }
      if (top !== null) newest = Math.max(newest ?? 0, top);
    });
  });
  const still = { duration: 0 };
  const arrive = (node: HTMLElement, id: number) => (arrived.has(id) ? () => {
    // "Show all" counts towards the height it opens to. Added afterwards, it would push the list down in one jump.
    const text = node.querySelector<HTMLElement>('.day-text');
    if (text && text.scrollHeight > text.clientHeight + 2) flushSync(() => longRows.add(id));
    return unfold(node);
  } : still);
  const remove = (node: HTMLElement, id: number) => (deleted.delete(id) && !recents.some((entry) => entry.id === id) ? listItemCollapse(node) : still);

  let menu = $state.raw<{ entry: Entry; trigger: HTMLElement; keyboard: boolean } | null>(null);

  function toggleMenu(entry: Entry, event: MouseEvent & { currentTarget: HTMLElement }) {
    menu = menu?.entry.id === entry.id ? null : { entry, trigger: event.currentTarget, keyboard: event.detail === 0 };
  }

  // Built on click: the app version loads after this list first renders.
  function reportFailure() {
    const url = feedbackUrl(appStore.appVersion);
    if (url) void openExternal(url);
  }

  // ---- Virtual list ----

  const HEADER_HEIGHT = 53;
  const LINE_HEIGHT = 21;
  const ROW_PADDING = 25;
  const MAX_LINES = 3;
  /** Matches the media query below: rows stop using columns at this window width. */
  const STACK_BELOW = 900;
  /** Start loading the next page this far before the end. */
  const LOAD_AHEAD_PX = 1500;

  let scroller: HTMLElement | null = null;
  let listEl = $state<HTMLElement | null>(null);
  let headEl = $state<HTMLElement | null>(null);
  let view = $state.raw<VirtualView>({ start: 0, end: 24, above: 0, below: 0 });
  let day = $state('');
  const visible = $derived(items.slice(view.start, view.end));

  const heights = new Map<string, number>();
  let tops: Float64Array = new Float64Array(1);
  let rowExtra = ROW_PADDING;
  let charsPerLine = 90;
  let userScrolled = false;
  /** The width the known heights belong to. */
  let settledWidth = 0;
  /** The first entry that starts below the sticky head, and how far below. A new width puts it back there. */
  let reading: { key: string; offset: number } | null = null;
  /** When someone started the scroll that is still moving. A new width in that moment must not take them back. */
  let scrolledAt = -Infinity;
  /** For input that moved nothing, so no end of it is reported either. */
  const SCROLLING_MS = 300;
  const SCROLL_KEYS = new Set(['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End', ' ']);
  /** End was pressed. The rows it reaches are only measured on the way, so it can stop short of the last one. */
  let toEnd = false;

  function heightOf(item: RenderItem): number {
    const measured = heights.get(item.key);
    if (measured) return measured;
    if (item.type === 'header') return HEADER_HEIGHT;
    return rowExtra + LINE_HEIGHT * Math.min(MAX_LINES, Math.ceil(item.entry.clean_text.length / charsPerLine) || 1);
  }

  function relayout() {
    tops = offsets(items.length, (index) => heightOf(items[index]));
  }

  /** Where the viewport starts inside the list. Read from layout, so anything above may change size freely. */
  function scrolledPast(): number {
    return scroller && listEl ? scroller.getBoundingClientRect().top - listEl.getBoundingClientRect().top : 0;
  }

  function refreshView() {
    if (!scroller || !listEl) return;
    // Between a new width and new heights, positions say nothing. settleWidth follows in the next frame.
    if (settledWidth && listEl.clientWidth !== settledWidth) return;
    const scrolled = scrolledPast();
    const next = viewFor(tops, scrolled, scroller.clientHeight);
    if (next.start !== view.start || next.end !== view.end || next.above !== view.above || next.below !== view.below) view = next;
    const edge = scrolled + (headEl?.offsetHeight ?? 0);
    const index = indexAt(tops, edge);
    const top = items[index];
    if (top && top.label !== day) day = top.label;
    reading = edge > 0 && top ? firstOnScreen() ?? { key: top.key, offset: tops[index] - edge } : null;
  }

  /** Asks the page and not `tops`, which can be a few pixels behind it. That is enough to pick the wrong row at the edge. */
  function firstOnScreen(): typeof reading {
    if (!scroller || !listEl) return null;
    const { top, bottom } = scroller.getBoundingClientRect();
    const edge = top + (headEl?.offsetHeight ?? 0);
    for (const row of listEl.children) {
      const known = keyOf.get(row);
      const offset = known ? row.getBoundingClientRect().top - edge : -Infinity;
      // Past the end of the window means one long entry fills it, or the rows here are still to be drawn.
      if (known && offset >= -1) return edge + offset < bottom ? { key: known.key, offset } : null;
    }
    return null;
  }

  function maybeLoadOlder() {
    if (!userScrolled || !hasMoreHistory || loadingMore || !scroller) return;
    if (scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < LOAD_AHEAD_PX) onLoadOlder();
  }

  function onScroll() {
    refreshView();
    maybeLoadOlder();
  }

  $effect.pre(() => {
    // Rows were added, removed or filtered. Drop what belonged to the ones that are gone.
    const keys = new Set(items.map((item) => item.key));
    for (const key of heights.keys()) if (!keys.has(key)) heights.delete(key);
    relayout();
    day = items[Math.min(untrack(() => view.start), items.length - 1)]?.label ?? '';
  });

  // Not when the view itself changes: that moves the rows, which can ask for the old view back, over and over
  // before the browser measures anything. Scrolling and measuring already refresh it, once a frame.
  $effect(() => {
    items;
    listEl;
    untrack(refreshView);
  });

  const keyOf = new WeakMap<Element, { key: string; id: number | null; order: Order }>();
  // Chromium holds the reading position itself when rows above change height. WebKit does not.
  const holdsPosition = typeof CSS !== 'undefined' && CSS.supports('overflow-anchor', 'auto');

  /**
   * Changing rows inside a size observer makes the browser measure again in the same frame, and it reports the leftovers
   * as an error. So observers only take notes, and the list changes once at the start of the next frame.
   */
  let settleFrame = 0;
  const settle = () => { settleFrame ||= requestAnimationFrame(settleNow); };
  const overflowing = new Map<number, boolean>();
  let widthChanged: HTMLElement | null = null;

  const rowObserver = new ResizeObserver((entries) => {
    for (const { target, borderBoxSize } of entries) {
      const row = keyOf.get(target);
      const height = borderBoxSize?.[0]?.blockSize ?? 0;
      if (!row || height <= 0) continue;
      if (heights.get(row.key) !== height) {
        heights.set(row.key, height);
        settle();
      }
      if (row.id !== null && !openRows.has(row.id)) {
        const text = target.querySelector<HTMLElement>('.day-text');
        const long = Boolean(text && text.scrollHeight > text.clientHeight + 2);
        if (long !== longRows.has(row.id)) { overflowing.set(row.id, long); settle(); }
      }
    }
  });

  function settleNow() {
    settleFrame = 0;
    for (const [id, long] of overflowing) if (long) longRows.add(id); else longRows.delete(id);
    overflowing.clear();
    if (widthChanged) return settleWidth(widthChanged);
    if (!scroller) return;
    const scrolled = scrolledPast();
    const anchor = indexAt(tops, scrolled);
    const before = tops[anchor];
    relayout();
    if (!holdsPosition && scrolled > 0 && tops[anchor] !== before) scroller.scrollTop += tops[anchor] - before;
    refreshView();
  }

  function measured(node: HTMLElement, item: RenderItem) {
    const id = item.type === 'row' && (item.entry.clean_text.length > MAYBE_LONG || item.entry.clean_text.includes('\n')) ? item.entry.id : null;
    keyOf.set(node, { key: item.key, id, order: itemOrder(item) });
    playing?.join(node);
    rowObserver.observe(node);
    return { destroy: () => rowObserver.unobserve(node) };
  }

  /** Widths decide how text wraps, so remembered heights are only good for one width. */
  function watchWidth(node: HTMLElement) {
    let width = 0;
    const observer = new ResizeObserver(() => {
      const next = node.clientWidth;
      if (!next || next === width) return;
      width = next;
      widthChanged = node;
      settle();
    });
    observer.observe(node);
    return { destroy: () => { observer.disconnect(); widthChanged = null; } };
  }

  function settleWidth(node: HTMLElement) {
    widthChanged = null;
    const stacked = window.innerWidth <= STACK_BELOW;
    charsPerLine = Math.max(20, Math.floor((stacked ? node.clientWidth : node.clientWidth - 230) / 6.7));
    rowExtra = ROW_PADDING + (stacked ? 24 : 0);
    heights.clear();
    for (const row of node.querySelectorAll<HTMLElement>('[data-item]')) {
      const known = keyOf.get(row);
      if (known) heights.set(known.key, row.getBoundingClientRect().height);
    }
    relayout();
    settledWidth = node.clientWidth;
    holdReading();
    refreshView();
  }

  /** Keeps the entry being read where it was, although every entry above it now has another height. */
  function holdReading() {
    const index = reading ? items.findIndex((item) => item.key === reading?.key) : -1;
    if (!scroller || !listEl || !reading || index < 0 || performance.now() - scrolledAt < SCROLLING_MS) return;
    const head = headEl?.offsetHeight ?? 0;
    const { key, offset } = reading;
    // Draw the rows around it first, so the place it moves to is measured and not guessed.
    const next = viewFor(tops, tops[index] - offset - head, scroller.clientHeight);
    flushSync(() => { view = next; });
    const row = [...listEl.querySelectorAll('[data-item]')].find((node) => keyOf.get(node)?.key === key);
    if (row) scroller.scrollTop += row.getBoundingClientRect().top - scroller.getBoundingClientRect().top - head - offset;
  }

  // ---- Another search or app ----

  let bodyEl = $state<HTMLElement | null>(null);
  let shownFor = untrack(() => resultsFor);
  let playing: ReturnType<typeof playMoves> | null = null;
  /** Where the rows on their way out belong, in case the next filter wants them back. */
  let leaving = new Map<string, Order>();

  /** A heading's key names the first entry under it. Here it is the same heading as long as the day is. */
  const sameKey = (key: string) => key.replace(/^(day-.+)-\d+$/, '$1');

  function rowsDrawn(): { boxes: Box[]; nodes: Map<string, HTMLElement> } {
    const boxes: Box[] = [];
    const nodes = new Map<string, HTMLElement>();
    for (const node of listEl?.children ?? []) {
      const known = keyOf.get(node);
      if (!known) continue;
      const key = sameKey(known.key);
      const { top, height } = node.getBoundingClientRect();
      boxes.push({ key, top, height, order: known.order });
      nodes.set(key, node as HTMLElement);
    }
    return { boxes, nodes };
  }

  $effect.pre(() => {
    if (resultsFor === shownFor) return;
    shownFor = resultsFor;
    untrack(() => {
      if (!scroller || !bodyEl || !headEl) return;
      const [ceiling, floor] = [headEl.getBoundingClientRect().bottom, scroller.getBoundingClientRect().bottom];
      const { boxes, nodes } = rowsDrawn();
      // Rows that are still folding away from the last change are on screen too.
      for (const node of bodyEl.querySelectorAll<HTMLElement>('.leaving-rows > *')) {
        const key = node.dataset.key ?? '';
        const order = leaving.get(key);
        if (!order || nodes.has(key)) continue;
        const { top, height } = node.getBoundingClientRect();
        boxes.push({ key, top, height, order });
        nodes.set(key, node);
      }
      const before = boxes.filter((box) => box.top < floor && box.top + box.height > ceiling);
      const looks = new Map<string, Look>();
      for (const { key } of before) {
        const look = lookOf(nodes.get(key)!);
        if (look) looks.set(key, look);
      }
      menu = null;
      // Results start at the top of the list, wherever someone was in the old one.
      const scrollTop = scroller.scrollTop - Math.max(0, ceiling - bodyEl.getBoundingClientRect().top);
      playing?.end();
      void tick().then(() => rearrange(before, nodes, looks, scrollTop));
    });
  });

  /** The rows that match move up to the top of the list while the others fold away, and the other way around. */
  function rearrange(before: Box[], old: Map<string, HTMLElement>, looks: Map<string, Look>, scrollTop: number) {
    if (!scroller || !bodyEl) return;
    const body = bodyEl;
    const { style } = body;
    const floor = scroller.getBoundingClientRect().bottom;
    const padding = parseFloat(getComputedStyle(body.parentElement ?? body).paddingBottom) || 0;
    const fill = (less: number) => { style.minHeight = `${Math.max(0, floor - body.getBoundingClientRect().top - less)}px`; };
    // A short list must not pull the page down, away from where the search field is.
    style.minHeight = scrollTop > 0 ? `${floor + scrollTop}px` : '';
    if (scroller.scrollTop !== scrollTop) scroller.scrollTop = scrollTop;
    refreshView();
    flushSync();
    const { boxes, nodes } = rowsDrawn();
    // "Show all" counts towards where the rows end up. The size observer would only add it in the next frame.
    let longer = false;
    for (const node of nodes.values()) {
      const id = keyOf.get(node)?.id ?? null;
      const text = id === null || longRows.has(id) || openRows.has(id) ? null : node.querySelector<HTMLElement>('.day-text');
      if (text && text.scrollHeight > text.clientHeight + 2) { longRows.add(id!); longer = true; }
    }
    if (longer) flushSync();
    if (reducedMotionEnabled()) {
      if (scrollTop > 0) fill(padding);
      listEl?.animate([{ opacity: 0.35 }, { opacity: 1 }], { duration: motionMs(MOTION_MS.base), easing: 'ease-out' });
      return;
    }
    const listed = new Set(items.map((item) => sameKey(item.key)));
    const after = longer ? rowsDrawn().boxes : boxes;
    leaving = new Map(before.map((box) => [box.key, box.order]));
    // Rows on their way in or out reach past the end of the list. The page must not grow a scroll bar for them.
    fill(0);
    style.marginBottom = `${-padding}px`;
    style.overflowY = 'clip';
    playing = playMoves(body, planMoves(before, after, (key) => listed.has(key)), new Map([...old, ...nodes]), looks, () => {
      playing = null;
      style.marginBottom = style.overflowY = '';
      if (scrollTop > 0) fill(padding);
      else style.minHeight = '';
    });
  }

  onMount(() => {
    const target = document.querySelector<HTMLElement>('.content');
    if (!target) return;
    scroller = target;
    const markScrolled = (event: Event) => {
      userScrolled = true;
      const key = event instanceof KeyboardEvent ? event.key : null;
      if (key !== null ? SCROLL_KEYS.has(key) : event.type !== 'pointerdown') scrolledAt = performance.now();
      toEnd = key === 'End' && !(event.target instanceof Element && event.target.closest('input, textarea, select'));
    };
    const onScrollEnd = () => {
      // Unless a new width is still being worked out: that has not taken in where this scroll went.
      if (listEl?.clientWidth === settledWidth) scrolledAt = -Infinity;
      if (!toEnd) return;
      if (target.scrollHeight - target.scrollTop - target.clientHeight > 1) target.scrollTop = target.scrollHeight;
      else toEnd = false;
    };
    const intents = ['wheel', 'touchmove', 'keydown', 'pointerdown'] as const;
    target.addEventListener('scroll', onScroll, { passive: true });
    target.addEventListener('scrollend', onScrollEnd, { passive: true });
    window.addEventListener('resize', refreshView, { passive: true });
    for (const name of intents) target.addEventListener(name, markScrolled, { passive: true });
    refreshView();
    return () => {
      target.removeEventListener('scroll', onScroll);
      target.removeEventListener('scrollend', onScrollEnd);
      window.removeEventListener('resize', refreshView);
      for (const name of intents) target.removeEventListener(name, markScrolled);
      rowObserver.disconnect();
      cancelAnimationFrame(settleFrame);
      playing?.end();
      scroller = null;
    };
  });
</script>

{#if cancelledEntry || failedEntry}
  <div class="recovery">
    {#if cancelledEntry}
      <Callout
        severity="info"
        class="banner-row"
        action={{ label: resumingCancelled ? 'Continuing…' : 'Continue', onclick: onContinueCancelled, disabled: resumingCancelled }}
        secondaryAction={{ label: 'Discard', onclick: onDismissCancelled, disabled: resumingCancelled }}
      >
        <span class="day-text">{cancelledEntry.kind === 'interrupted' ? 'A dictation was interrupted' : 'You cancelled a recording'} at {fmtTime(cancelledEntry.created_at)}. Continue to finish it.</span>
      </Callout>
    {/if}
    {#if failedEntry}
      <Callout
        severity="error"
        class="banner-row failed-row"
        action={{ label: retrying ? 'Retrying…' : 'Retry', onclick: onRetry, disabled: retrying }}
        secondaryAction={feedbackUrl(appStore.appVersion) ? { label: 'Report this problem', onclick: reportFailure } : undefined}
      >
        <span class="day-text">Your dictation at {fmtTime(failedEntry.created_at)} could not be transcribed. Retry uses the same recording.</span>
      </Callout>
    {/if}
  </div>
{/if}

{#if loading}
  <div class="empty-state loading-state" role="status" aria-live="polite">
    <p class="empty-h">Loading history…</p>
  </div>
{:else if historyError}
  <div class="empty-state" role="alert">
    <p class="empty-h">History could not be loaded</p>
    <p class="empty-sub">{historyError}</p>
    <button type="button" class="btn-ghost" onclick={onRetryHistory}>Try again</button>
  </div>
{:else if recents.length === 0 && !filtersActive && !resultsFor}
  {#if !cancelledEntry && !failedEntry}
    <div class="empty-state">
      <span class="empty-icon"><Icon name="mic" size={20} /></span>
      <p class="empty-h">No dictations yet</p>
      <p class="empty-sub">What you say shows up here, so you can copy it again later.</p>
    </div>
  {/if}
{:else}
  <div class="history-head" bind:this={headEl}>
    <h2 class="history-day">{#key day}<span in:fly={{ y: motionPx(5), duration: motionMs(MOTION_MS.base) }}>{recents.length === 0 ? 'History' : day}</span>{/key}</h2>
    <HistoryToolbar {search} {apps} {installedApps} {appFilter} {onSearchChange} {onAppFilterChange} />
  </div>

  <div class="history-body" bind:this={bodyEl}>
  {#if recents.length === 0}
    <div class="empty-state" in:fade={{ duration: motionMs(MOTION_MS.base), delay: 220 }}>
      <p class="empty-h">No matches</p>
      <p class="empty-sub">Nothing in your history matches this search.</p>
      <button type="button" class="btn-ghost" onclick={onClearFilters}>Clear filters</button>
    </div>
  {:else}
    <div class="history-list" bind:this={listEl} use:watchWidth>
      <div style:height="{view.above}px"></div>
      {#each visible as item (item.key)}
        {#if item.type === 'header'}
          <div class="day-head" data-item use:measured={item}>{item.label}</div>
        {:else}
          {@const entry = item.entry}
          {@const open = openRows.has(entry.id)}
          <!-- A shortcut for the mouse. The keyboard has the Copy button in the same row. -->
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
          <div
            class="day-row"
            class:menu-open={menu?.entry.id === entry.id}
            class:just-copied={copiedId === entry.id}
            data-item
            use:measured={item}
            in:arrive|global={entry.id}
            out:remove|global={entry.id}
            onpointerdown={() => { hadSelection = hasSelection(); }}
            onclick={(event) => copyFromRow(entry, event)}
          >
            {#if copiedId === entry.id || arrived.has(entry.id)}<span class="copy-wash" aria-hidden="true"></span>{/if}
            <div class="day-app" title={details(entry)}>
              {#if entry.website_domain}
                <SiteIcon domain={entry.website_domain} size={18} />
              {:else if entry.app_name}
                <AppIcon exe={entry.app_name} label={labels(entry.app_name)} size={18} />
              {:else}
                <span class="day-app-none"><Icon name="mic" size={14} /></span>
              {/if}
              <span class="day-app-name">{source(entry)}</span>
            </div>
            <div class="day-main">
              <div class="day-text" class:open>{#if search.trim()}<Highlight parts={splitText(entry.clean_text, search)} />{:else}{entry.clean_text}{/if}</div>
              {#if longRows.has(entry.id) || open}
                <button type="button" class="day-more" aria-expanded={open} onclick={(event) => void toggleOpen(entry.id, event.currentTarget)}>{open ? 'Show less' : 'Show all'}</button>
              {/if}
            </div>
            <div class="day-end" class:copied={copiedId === entry.id}>
              <time class="day-time ui-num" datetime={entry.created_at}>{#if copiedId === entry.id}<CopiedMark />{:else}<span in:fade={{ duration: motionMs(MOTION_MS.base) }}>{fmtTime(entry.created_at)}</span>{/if}</time>
              <div class="day-actions">
                <button type="button" class="icon-btn" class:copied={copiedId === entry.id} aria-label={copiedId === entry.id ? 'Copied' : 'Copy'} title="Copy" onclick={() => onCopy(entry)}>
                  <Icon name={copiedId === entry.id ? 'check' : 'copy'} size={15} stroke={copiedId === entry.id ? 2.25 : 1.75} />
                </button>
                <button
                  type="button"
                  class="icon-btn"
                  aria-label="More actions"
                  title="More actions"
                  aria-haspopup="menu"
                  aria-expanded={menu?.entry.id === entry.id}
                  onclick={(event) => toggleMenu(entry, event)}
                ><Icon name="more" size={15} /></button>
              </div>
            </div>
          </div>
        {/if}
      {/each}
      <div style:height="{view.below}px"></div>
    </div>
    {#if hasMoreHistory}
      <div class="load-older">
        <button type="button" class="btn-ghost" onclick={onLoadOlder} disabled={loadingMore}>{loadingMore ? 'Loading…' : 'Load older'}</button>
      </div>
    {/if}
  {/if}
  </div>
{/if}

{#if menu}
  {@const { entry, trigger, keyboard } = menu}
  {#key entry.id}
    <HistoryRowMenu
      {trigger}
      {keyboard}
      note={details(entry)}
      oncopy={() => onCopy(entry)}
      onviewlogs={() => onViewLogs(entry)}
      ondelete={() => { deleted.add(entry.id); onDelete(entry); }}
      onclose={() => { menu = null; }}
    />
  {/key}
{/if}

<style>
  .recovery { position: relative; z-index: 7; display: flex; flex-direction: column; gap: 8px; margin-bottom: 24px; }

  /* Stays in view while scrolling. The top padding keeps it clear of the window buttons, and lies under what comes before it. */
  .history-head {
    position: sticky;
    z-index: 6;
    top: 0;
    display: flex;
    align-items: center;
    gap: 16px;
    margin-inline: -10px;
    margin-top: -4px;
    padding: 6px 10px 8px;
    background: var(--paper);
  }
  .history-head::after { content: ''; position: absolute; inset: auto 10px 0; height: 1px; background: var(--line); }
  :global(:is(.app-linux, .app-windows, .app-macos)) .history-head { padding-top: var(--native-titlebar-height, 36px); margin-top: calc(2px - var(--native-titlebar-height, 36px)); }

  .history-day { flex: 0 0 auto; margin: 0; color: var(--ink-strong); font-size: var(--fs-body); font-weight: 600; line-height: 30px; }
  .history-day span { display: inline-block; }

  .history-body { position: relative; }
  .history-body > :global(.leaving-rows) { position: absolute; inset: 0; pointer-events: none; }
  .history-body > :global(.leaving-rows > *) { box-sizing: border-box; }

  .day-head {
    box-sizing: border-box;
    padding: 24px 0 8px;
    border-bottom: 1px solid var(--line);
    color: var(--ink-strong);
    font-size: var(--fs-body);
    font-weight: 600;
    line-height: 20px;
  }

  .day-row {
    position: relative;
    isolation: isolate;
    display: grid;
    grid-template-columns: 132px minmax(0, 1fr) 66px;
    column-gap: 16px;
    padding: 12px 0;
    border-bottom: 1px solid var(--line-soft);
  }
  /* Clear of the sticky heading when scrolled to or focused. */
  .day-row,
  .day-row button { scroll-margin-top: 96px; }
  /* The highlight reaches past the text, so rows line up with the page title. */
  .day-row::before {
    content: '';
    position: absolute;
    z-index: -1;
    inset: 0 -10px;
    border-radius: var(--r-sm);
    background: var(--paper-2);
    opacity: 0;
    transition: opacity var(--ui-duration-base) var(--ui-ease-out), background-color var(--ui-duration-press) var(--ui-ease-out);
  }
  .day-row:hover::before,
  .day-row.menu-open::before { opacity: 1; transition-duration: 60ms; }

  .day-app { display: flex; align-items: center; gap: 9px; min-width: 0; height: 21px; color: var(--ink-mute); font-size: var(--fs-small); }
  .day-app-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .day-app-none { display: grid; place-items: center; flex: 0 0 18px; color: var(--ink-faint); }

  .day-main { min-width: 0; }
  .day-text {
    display: -webkit-box;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    color: var(--ink-strong);
    font-size: var(--fs-body);
    line-height: 21px;
    overflow-wrap: anywhere;
  }
  .day-text.open, .day-text:global(.closing) { display: block; white-space: pre-wrap; }
  .recovery .day-text { display: inline; color: inherit; font-size: inherit; line-height: inherit; }

  .day-more { margin: 4px 0 0; padding: 0; border: 0; background: none; color: var(--ink-mute); font: 500 var(--fs-small)/18px var(--sans); }
  .day-more:hover { color: var(--ink); text-decoration: underline; text-underline-offset: 3px; }
  .day-more:focus-visible { outline: 2px solid var(--focus); outline-offset: 3px; border-radius: 2px; }

  /* The time gives its place to the actions, so a row never changes size. */
  .day-end { position: relative; height: 21px; text-align: right; }
  .day-time { color: var(--ink-mute); font-size: var(--fs-small); line-height: 21px; white-space: nowrap; }
  .day-actions { position: absolute; top: -4px; right: -6px; display: flex; gap: 2px; opacity: 0; transition: opacity var(--ui-duration-fast) var(--ui-ease-out); }
  .day-time { transition: opacity var(--ui-duration-fast) var(--ui-ease-out); }
  .day-row:hover .day-actions,
  .day-row:has(:focus-visible) .day-actions,
  .menu-open .day-actions { opacity: 1; }
  .day-row:hover .day-time,
  .day-row:has(:focus-visible) .day-time,
  .menu-open .day-time { opacity: 0; }
  /* For a moment "Copied" takes the place of both. */
  .day-row .day-end.copied .day-time { display: flex; justify-content: flex-end; opacity: 1; }
  .day-row .day-end.copied .day-actions { opacity: 0; }
  /* Moving on to the next button brings them back, so focus is never on something hidden. */
  .day-row .day-end.copied:has(.icon-btn:not(.copied):focus-visible) .day-actions { opacity: 1; }
  .day-row .day-end.copied:has(.icon-btn:not(.copied):focus-visible) .day-time { opacity: 0; }
  .day-actions .copied { color: var(--voice-ink); }

  /* A copied row is read once: the voice color runs along the words and is gone. */
  .copy-wash { position: absolute; z-index: -1; inset: 0 -10px; overflow: hidden; border-radius: var(--r-sm); pointer-events: none; }
  .copy-wash::before {
    content: '';
    position: absolute;
    inset: 0;
    background: linear-gradient(90deg, transparent, color-mix(in srgb, var(--voice) 10%, transparent) 40%, color-mix(in srgb, var(--voice) 34%, transparent) 96%, transparent);
    transform: translateX(-100%);
    animation: copy-wash 820ms cubic-bezier(0.4, 0.2, 0.5, 1);
  }
  @keyframes copy-wash { to { transform: translateX(100%); } }
  .just-copied .day-app > :global(:first-child) { animation: copy-hop 420ms var(--ui-ease-spring); }
  @keyframes copy-hop { 40% { transform: translateY(-3px) scale(1.12); } }
  @media (prefers-reduced-motion: reduce) {
    .copy-wash::before { animation: copy-glow 500ms var(--ui-ease-out); background: color-mix(in srgb, var(--voice) 16%, transparent); transform: none; opacity: 0; }
    .just-copied .day-app > :global(:first-child) { animation: none; }
  }
  @keyframes copy-glow { from { opacity: 1; } }

  @media (hover: hover) {
    .day-row { cursor: pointer; }
    .day-row:active:not(:has(button:active))::before { background: var(--control-active); }
  }
  /* The buttons come out of the edge the time leaves toward. */
  @media (hover: hover) and (prefers-reduced-motion: no-preference) {
    .day-actions .icon-btn { translate: 6px 0; transition: translate var(--ui-duration-base) var(--ui-ease-out), background-color var(--ui-duration-fast) var(--ui-ease-out), color var(--ui-duration-fast) var(--ui-ease-out), transform var(--ui-duration-press) var(--ui-ease-out); }
    .day-row:hover .day-actions .icon-btn,
    .day-row:has(:focus-visible) .day-actions .icon-btn,
    .menu-open .day-actions .icon-btn { translate: 0 0; }
  }

  .load-older { display: flex; justify-content: center; padding-top: 20px; }

  .empty-state { display: flex; flex-direction: column; align-items: center; padding: 56px 16px; text-align: center; }
  .empty-icon { display: grid; place-items: center; width: 44px; height: 44px; margin-bottom: 12px; border-radius: var(--r-md); background: var(--paper-2); color: var(--ink-mute); }
  .empty-h { margin: 0; color: var(--ink-strong); font-size: var(--fs-lead); font-weight: 600; }
  .empty-sub { margin: 4px 0 0; max-width: 44ch; color: var(--ink-mute); font-size: 13px; line-height: 1.5; text-wrap: balance; }
  .empty-state button { margin-top: 16px; }

  /* History usually loads within a few frames. Only a slow load shows the placeholder. */
  .loading-state { animation: loading-in var(--ui-duration-base) var(--ui-ease-out) 400ms both; }
  @keyframes loading-in { from { opacity: 0; } }

  /* No room for columns: who and when on one line, the words below. */
  @media (max-width: 900px) {
    .day-row { grid-template-columns: minmax(0, 1fr) auto; row-gap: 3px; }
    .day-main { grid-column: 1 / -1; grid-row: 2; }
  }

  /* Touch has no hover, so the actions sit next to the time. */
  @media (hover: none) {
    .day-end { display: flex; align-items: center; gap: 4px; }
    .day-actions { position: static; margin: -10px -8px -10px 0; gap: 0; opacity: 1; }
    /* A tap leaves its hover fill behind, which would sit on the text below. */
    .day-actions .icon-btn { width: 40px; height: 40px; }
    .day-actions .icon-btn:not(:active) { background: none; }
    .day-row::before { content: none; }
    .day-row:hover .day-time,
    .day-row .day-end.copied .day-actions { opacity: 1; }
  }
  @media (hover: none) and (min-width: 901px) {
    .day-row { grid-template-columns: 132px minmax(0, 1fr) max-content; }
    .day-end { min-width: 146px; justify-content: flex-end; }
  }
</style>
