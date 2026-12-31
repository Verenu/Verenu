<script lang="ts">
  import { tick, type Snippet } from 'svelte';
  import { quartOut } from 'svelte/easing';
  import { Tween } from 'svelte/motion';
  import AppIcon from '../components/AppIcon.svelte';
  import Callout from '../components/Callout.svelte';
  import Dialog from '../components/Dialog.svelte';
  import Icon from '../components/Icon.svelte';
  import type { InstalledApp } from '../appMappings';
  import { formatIpcError } from '../errors';
  import { feedbackUrl } from '../feedback';
  import { openExternal } from '../openExternal';
  import { appStore } from '../stores';
  import { invoke } from '../tauri';
  import { fmtDate, fmtTime, localDayKey, type Entry, type Stats } from '../views/home/helpers';
  import { fmtDuration } from '../views/insights/helpers';
  import { reducedMotionEnabled } from '../motion';
  import WordChange from '../views/home/WordChange.svelte';
  import { flip } from './flip';
  import { haptic, shareText } from './native';
  import { appBadges } from '../appBadges.svelte';
  import { goTab, phoneAppLabel } from './phone.svelte';
  import PhoneEntry from './PhoneEntry.svelte';
  import PhoneStack from './PhoneStack.svelte';

  let {
    recents, stats, statsLoaded, deletedWords, failedEntry, cancelledEntry, loading, historyError, hasMoreHistory, loadingMore, retrying,
    resumingCancelled, copiedId, apps, installedApps, appFilter, notices,
    onRetryHistory, onAppFilterChange, onRetry, onContinueCancelled, onDismissCancelled, onLoadOlder, onCopy, onViewLogs, onDelete,
  }: {
    recents: Entry[];
    stats: Stats;
    statsLoaded: boolean;
    deletedWords: number;
    failedEntry: { created_at: string } | null;
    cancelledEntry: { created_at: string; kind?: 'cancelled' | 'interrupted' } | null;
    loading: boolean;
    historyError: string;
    hasMoreHistory: boolean;
    loadingMore: boolean;
    retrying: boolean;
    resumingCancelled: boolean;
    copiedId: number | null;
    apps: string[];
    installedApps: InstalledApp[];
    appFilter: string | null;
    notices: Snippet;
    onRetryHistory: () => void;
    onAppFilterChange: (app: string | null) => void;
    onRetry: () => void;
    onContinueCancelled: () => void;
    onDismissCancelled: () => void;
    onLoadOlder: () => void;
    onCopy: (entry: Entry) => void;
    onViewLogs: (entry: Entry) => void;
    onDelete: (entry: Entry) => void;
  } = $props();

  const labels = $derived.by(() => {
    const known = new Map<string, string>();
    const inventory = installedApps;
    void appBadges.names;
    return (app: string) => {
      let label = known.get(app);
      if (label === undefined) {
        label = phoneAppLabel(app, inventory);
        known.set(app, label);
      }
      return label;
    };
  });
  const source = (entry: Entry) => entry.website_domain || (entry.app_name ? labels(entry.app_name) : 'Unknown app');

  const days = $derived.by(() => {
    const out: { key: string; label: string; entries: Entry[] }[] = [];
    for (const entry of recents) {
      const key = localDayKey(entry.created_at);
      const last = out[out.length - 1];
      if (last?.key === key) last.entries.push(entry);
      else out.push({ key, label: fmtDate(entry.created_at), entries: [entry] });
    }
    return out;
  });
  const wordsToday = $derived(stats.words_today ?? (days[0]?.label === 'Today' ? days[0].entries.reduce((sum, entry) => sum + entry.words, 0) : 0));
  const today = Tween.of(() => wordsToday, { duration: () => (reducedMotionEnabled() ? 0 : 520), easing: quartOut });
  const nothingYet = $derived(!loading && !historyError && recents.length === 0 && !failedEntry && !cancelledEntry);

  // ---- Opening one ----
  let list = $state<HTMLElement | null>(null);
  let openId = $state<number | null>(null);
  $effect(() => { if (openId !== null && !recents.some((entry) => entry.id === openId)) openId = null; });

  /** The others step back only while the open one is on screen, so the rest of the list stays readable. */
  let reading = $state(false);
  $effect(() => {
    reading = openId !== null;
    const node = openId === null ? null : list?.querySelector(`[data-entry="${openId}"]`);
    if (!node || typeof IntersectionObserver === 'undefined') return;
    const watch = new IntersectionObserver(([seen]) => (reading = seen.isIntersecting));
    watch.observe(node);
    return () => watch.disconnect();
  });

  async function toggle(id: number) {
    haptic('light');
    await flip(list, '.entry, .day-head', () => { openId = openId === id ? null : id; });
    if (openId !== id) return;
    // Its buttons may have opened under the dock.
    const node = list?.querySelector<HTMLElement>(`[data-entry="${id}"]`);
    const scroller = node?.closest<HTMLElement>('.page');
    if (!node || !scroller) return;
    const hidden = node.getBoundingClientRect().bottom - (scroller.getBoundingClientRect().bottom - 172);
    if (hidden > 0) scroller.scrollBy({ top: Math.min(hidden, node.getBoundingClientRect().top - 70), behavior: 'smooth' });
  }

  function copy(entry: Entry) {
    haptic('done');
    onCopy(entry);
  }
  function share(entry: Entry) {
    haptic('light');
    if (!shareText(entry.clean_text)) onCopy(entry);
  }

  // ---- More ----
  let more = $state.raw<Entry | null>(null);
  let armed = $state(false);
  function openMore(entry: Entry) { armed = false; more = entry; }
  const details = $derived(!more ? '' : [
    source(more), `${fmtDate(more.created_at)} at ${fmtTime(more.created_at)}`, `${more.words} ${more.words === 1 ? 'word' : 'words'}`,
    typeof more.duration_ms === 'number' && more.duration_ms > 0 ? fmtDuration(more.duration_ms) : '',
  ].filter(Boolean).join(', '));
  function remove() {
    if (!more) return;
    if (!armed) { armed = true; haptic('firm'); return; }
    const entry = more;
    more = null;
    results = results.filter((item) => item.id !== entry.id);
    void flip(list, '.entry, .day-head', () => {}).then(() => onDelete(entry));
  }

  // ---- Search ----
  let searching = $state(false);
  let query = $state('');
  let results = $state.raw<Entry[]>([]);
  let searched = $state('');
  let searchError = $state('');
  let resultId = $state<number | null>(null);
  let field = $state<HTMLInputElement | null>(null);
  let resultList = $state<HTMLElement | null>(null);
  let seq = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const SEARCH_LIMIT = 60;
  let hasOlderResults = $state(false);
  let loadingResults = $state(false);
  let olderFailed = $state(false);

  const search = (text: string, beforeId?: number) =>
    invoke<Entry[] | null>('get_recent', { limit: SEARCH_LIMIT, offset: 0, beforeId, search: text, appName: appFilter ?? undefined }).then((found) => found ?? []);

  function openSearch() {
    query = '';
    results = [];
    searched = '';
    searchError = '';
    resultId = null;
    searching = true;
  }
  function find() {
    clearTimeout(timer);
    const mine = ++seq;
    const text = query.trim();
    if (!text) { results = []; searched = ''; searchError = ''; return; }
    timer = setTimeout(() => {
      search(text)
        .then((found) => { if (mine === seq) { results = found; hasOlderResults = found.length === SEARCH_LIMIT; olderFailed = false; searched = text; searchError = ''; resultId = null; } })
        .catch((error) => { if (mine === seq) { results = []; searchError = formatIpcError(error, 'Could not search your dictations'); } });
    }, 120);
  }
  async function findOlder() {
    const newer = results;
    if (!newer.length || loadingResults) return;
    loadingResults = true;
    try {
      const found = await search(searched, newer[newer.length - 1].id);
      // Another search may have replaced the list meanwhile.
      if (results !== newer) return;
      results = [...newer, ...found];
      hasOlderResults = found.length === SEARCH_LIMIT;
      olderFailed = false;
    } catch {
      if (results === newer) olderFailed = true;
    } finally { loadingResults = false; }
  }

  // ---- App filter ----
  let filtering = $state(false);
  async function pickApp(app: string | null) {
    haptic('tick');
    filtering = false;
    if (app === appFilter) return;
    onAppFilterChange(app);
    await tick();
    list?.closest<HTMLElement>('.page')?.scrollTo({ top: 0 });
  }

  function report() {
    const url = feedbackUrl(appStore.appVersion);
    if (url) void openExternal(url);
  }
</script>

<PhoneStack tab="home" onend={() => { if (hasMoreHistory && !loadingMore) onLoadOlder(); }}>
  {#snippet root()}
    <div bind:this={list} class="ph-page home" class:reading>
      <div class="home-notices">{@render notices()}</div>

      {#if historyError}
        <Callout severity="error" title="Could not load your history" action={{ label: 'Try again', onclick: onRetryHistory }}>{historyError}</Callout>
      {/if}
      {#if cancelledEntry}
        <div class="ph-note">
          <p>{cancelledEntry.kind === 'interrupted' ? 'A dictation was interrupted' : 'You cancelled a recording'} at {fmtTime(cancelledEntry.created_at)}. Continue to finish it.</p>
          <div class="ph-note-actions"><button type="button" class="ph-btn main" disabled={resumingCancelled} onclick={onContinueCancelled}>{resumingCancelled ? 'Continuing…' : 'Continue'}</button><button type="button" class="ph-btn" disabled={resumingCancelled} onclick={onDismissCancelled}>Discard</button></div>
        </div>
      {/if}
      {#if failedEntry}
        <div class="ph-note bad">
          <p>Your dictation at {fmtTime(failedEntry.created_at)} could not be transcribed. Retry uses the same recording.</p>
          <div class="ph-note-actions"><button type="button" class="ph-btn main" disabled={retrying} onclick={onRetry}>{retrying ? 'Retrying…' : 'Retry'}</button>{#if feedbackUrl(appStore.appVersion)}<button type="button" class="ph-btn" onclick={report}>Report it</button>{/if}</div>
        </div>
      {/if}

      {#each days as day, i (day.key)}
        <section class="day" aria-label={day.label}>
          <header class="day-head">
            {#if i === 0}<h1 class="ph-title">{day.label}</h1>{:else}<h2 class="ph-title">{day.label}</h2>{/if}
            {#if i === 0 && day.label === 'Today' && statsLoaded && wordsToday > 0 && !appFilter}
              <button type="button" class="today" onclick={() => goTab('insights')}>{Math.round(today.current).toLocaleString()} {wordsToday === 1 ? 'word' : 'words'}<WordChange value={wordsToday} deleted={deletedWords} /></button>
            {/if}
          </header>
          {#each day.entries as entry (entry.id)}
            <PhoneEntry {entry} label={source(entry)} open={openId === entry.id} copied={copiedId === entry.id}
              ontoggle={() => void toggle(entry.id)} oncopy={() => copy(entry)} onshare={() => share(entry)} onmore={() => openMore(entry)} />
          {/each}
        </section>
      {/each}

      {#if loading && recents.length === 0}
        <div class="waiting" aria-busy="true" aria-label="Loading your dictations"><span></span><span></span><span></span></div>
      {:else if nothingYet}
        <h1 class="ph-title">{appFilter ? labels(appFilter) : 'Home'}</h1>
        <p class="ph-empty">{appFilter ? 'No dictations saved from this app.' : 'Nothing here yet. Tap the Verenu pill in any app and start talking.'}</p>
      {/if}
      {#if loadingMore}<p class="older" role="status">Loading older dictations…</p>{/if}
    </div>
  {/snippet}
  {#snippet rootTools()}
    <button type="button" class="dock-btn grow" aria-haspopup="dialog" onclick={openSearch}><Icon name="search" size={20} />Search</button>
    {#if apps.length > 1 || appFilter}
      <button type="button" class="dock-btn app-filter" class:on={appFilter !== null} aria-haspopup="dialog" onclick={() => (filtering = true)}>
        {#if appFilter}<AppIcon exe={appFilter} label={labels(appFilter)} size={20} /><span>{labels(appFilter)}</span>{:else}<Icon name="filter" size={20} /><span>All apps</span>{/if}
      </button>
    {/if}
  {/snippet}
</PhoneStack>

{#if searching}
  <Dialog title={appFilter ? `Search ${labels(appFilter)}` : 'Search'} class="sheet-tall sheet-field" initialFocus={() => field} onclose={() => (searching = false)}>
    <div bind:this={resultList} class="results">
      {#if searchError}<p class="ph-empty">{searchError}</p>
      {:else if searched && results.length === 0}<p class="ph-empty">Nothing found for "{searched}".</p>
      {:else if !searched}<p class="ph-empty">Find something you said.</p>{/if}
      {#each results as entry (entry.id)}
        <PhoneEntry {entry} label={source(entry)} when={fmtDate(entry.created_at)} query={searched} open={resultId === entry.id} copied={copiedId === entry.id}
          ontoggle={() => { haptic('light'); void flip(resultList, '.entry', () => { resultId = resultId === entry.id ? null : entry.id; }); }}
          oncopy={() => copy(entry)} onshare={() => share(entry)} onmore={() => openMore(entry)} />
      {/each}
      {#if hasOlderResults && results.length}<button type="button" class="ph-btn older-results" disabled={loadingResults || query.trim() !== searched} onclick={findOlder}>{loadingResults ? 'Loading…' : olderFailed ? 'Could not load older matches. Try again' : 'Show older matches'}</button>{/if}
    </div>
    {#snippet footer()}
      <label class="ph-field">
        <Icon name="search" size={20} />
        <input bind:this={field} bind:value={query} data-autofocus type="text" inputmode="search" enterkeyhint="search" aria-label="Search your dictations" placeholder="Search" autocomplete="off" autocapitalize="off" spellcheck="false"
          oninput={find} onkeydown={(event) => { if (event.key === 'Enter') field?.blur(); }} />
        {#if query}<button type="button" class="ph-clear" aria-label="Clear search" onclick={() => { query = ''; find(); field?.focus(); }}><Icon name="close" size={18} /></button>{/if}
      </label>
    {/snippet}
  </Dialog>
{/if}

{#if filtering}
  <Dialog title="Show dictations from" onclose={() => (filtering = false)}>
    <div class="ph-options" role="radiogroup" aria-label="Show dictations from">
      <button type="button" class="ph-option" role="radio" aria-checked={appFilter === null} onclick={() => void pickApp(null)}><Icon name="apps" size={24} /><span>All apps</span><Icon name="check" size={20} /></button>
      {#each apps as app (app)}
        <button type="button" class="ph-option" role="radio" aria-checked={appFilter === app} onclick={() => void pickApp(app)}><AppIcon exe={app} label={labels(app)} size={28} /><span>{labels(app)}</span><Icon name="check" size={20} /></button>
      {/each}
    </div>
  </Dialog>
{/if}

{#if more}
  {@const entry = more}
  <Dialog title="This dictation" description={details} layer={76} onclose={() => (more = null)}>
    <div class="ph-options">
      <button type="button" class="ph-option" onclick={() => { const picked = entry; more = null; onViewLogs(picked); }}><Icon name="file" size={22} /><span>View logs</span></button>
      <button type="button" class="ph-option danger" class:armed onclick={remove}><Icon name="trash" size={22} /><span>{armed ? 'Tap again to delete it for good' : 'Delete'}</span></button>
    </div>
  </Dialog>
{/if}

<style>
  .home-notices { display: grid; gap: 12px; }
  .home-notices:global(:has(> *)) { margin: 12px 0 8px; }
  .day + .day { margin-top: 20px; }
  .day-head { position: sticky; top: 0; z-index: 2; display: flex; align-items: baseline; justify-content: space-between; gap: 16px; background: var(--paper); }
  .today { --change-bottom: calc(100% - 14px); --change-left: auto; --change-right: 0; position: relative; min-height: 48px; margin: -12px 0; padding: 0; border: 0; background: none; color: var(--ink-mute); font: inherit; font-size: 15px; font-variant-numeric: tabular-nums; }
  .today:active { opacity: 0.6; }
  .reading :global(.entry:not(.open)) { opacity: 0.34; }
  .app-filter { max-width: 46%; }
  .app-filter span { overflow: hidden; text-overflow: ellipsis; }
  .older { margin: 16px 0; color: var(--ink-mute); font-size: 14px; text-align: center; }
  .older-results { width: 100%; margin: 12px 0 20px; white-space: normal; }
  .waiting { display: grid; gap: 28px; padding-top: 76px; animation: waiting-in 240ms 200ms both; }
  .waiting span { height: 84px; border-radius: 12px; background: var(--s1); }
  @keyframes waiting-in { from { opacity: 0; } }
</style>
