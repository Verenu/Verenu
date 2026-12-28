<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import { invoke, listen } from '../tauri';
  import { startPolling } from '../polling';
  import { formatIpcError } from '../stores';
  import { normalizeExe } from '../appMappings';
  import { MOTION_MS, motionPx, pageSwap } from '../motion';
  import { isAndroid } from '../platform';
  import { contextsStore, loadContexts, orderedContexts } from '../contextsStore.svelte';
  import { githubState, refreshGithub } from '../githubStore.svelte';
  import Callout from '../components/Callout.svelte';
  import CompactSelect from '../components/CompactSelect.svelte';
  import EmptyState from '../components/EmptyState.svelte';
  import Icon from '../components/Icon.svelte';
  import { formatAppLabel } from './home/helpers';
  import { haptic } from '../phone/native';
  import { currentTab, phone, phoneAppLabel } from '../phone/phone.svelte';
  import PhoneInsights from '../phone/PhoneInsights.svelte';
  import PhoneStack from '../phone/PhoneStack.svelte';
  import Segmented from '../components/Segmented.svelte';
  import HabitsTab from './insights/HabitsTab.svelte';
  import Overview from './insights/Overview.svelte';
  import PlacesTab from './insights/PlacesTab.svelte';
  import SpeedTab from './insights/SpeedTab.svelte';
  import WordsTab from './insights/WordsTab.svelte';
  import type { PricingSnapshot } from './insights/pricing';
  import { cachedInsights, cachedPricing, historyChanges, insightsSession as session, rememberInsights, rememberPricing, watchHistoryChanges } from './insights/session.svelte';
  import { overviewRows, TAB_TITLES } from './insights/overview';
  import type { InsightsTab } from './insights/story';
  import { EMPTY_INSIGHTS, RANGE_OPTIONS, type InsightsPayload, type InsightsPlace, type InsightsRange } from './insights/types';

  // Whatever was here last time is on screen in the first frame, then refreshed behind it.
  let data = $state.raw<InsightsPayload | null>(untrack(() => cachedInsights(session.range, session.contextId)));
  let pricing = $state.raw<PricingSnapshot | null>(cachedPricing());
  let status = $state<'loading' | 'loaded' | 'error'>('loading');
  let error = $state('');
  let page = $state<HTMLElement | null>(null);

  let fetchToken = 0;
  let mounted = false;

  const contexts = $derived(orderedContexts(contextsStore.contexts));
  const activeContext = $derived(contexts.find((context) => context.id === session.contextId) ?? null);
  const rangeText = $derived(data && data.range_days > 0 ? `the last ${data.range_days} days` : 'all your history');
  const never = $derived(data !== null && data.totals.total_words === 0 && data.totals.total_transcriptions === 0);
  const github = $derived(githubState.snapshot);

  const appNames = $derived(new Map(contextsStore.targets.map((target) => [normalizeExe(target.executable).replace(/\.exe$/, ''), target.app_name])));
  function placeName(name: string, kind: InsightsPlace['kind']): string {
    if (kind === 'site') return name;
    return appNames.get(normalizeExe(name).replace(/\.exe$/, '')) || (phone.on ? phoneAppLabel(name, contextsStore.installedApps) : formatAppLabel(name));
  }

  /** Zero stands for every group, since no group has that id. */
  const groupOptions = $derived([{ value: 0, label: 'All groups' }, ...contexts.map((context) => ({ value: context.id, label: context.name }))]);

  const rows = $derived(data ? overviewRows(data, pricing, placeName) : []);

  // A context group can be deleted while it is selected here.
  $effect(() => {
    if (session.contextId === null || contexts.length === 0) return;
    if (!contexts.some((context) => context.id === session.contextId)) untrack(() => pickContext(null));
  });

  async function load(opts?: { silent?: boolean }) {
    const token = ++fetchToken;
    const { range, contextId } = session;
    const history = historyChanges.count;
    // A read from before history changed may still hold deleted words. The change starts a new one.
    const outdated = () => !mounted || token !== fetchToken || history !== historyChanges.count;
    if (!opts?.silent) {
      status = 'loading';
      error = '';
    }
    try {
      const payload = await invoke<InsightsPayload>('get_insights', { days: range, contextId });
      if (outdated()) return;
      data = { ...EMPTY_INSIGHTS, ...payload };
      rememberInsights(range, contextId, data);
      status = 'loaded';
      error = '';
    } catch (err) {
      if (outdated()) return;
      console.error('IPC get_insights failed:', err);
      if (opts?.silent && data) {
        status = 'loaded';
        return;
      }
      error = formatIpcError(err, 'Could not load your insights');
      status = 'error';
    }
  }

  function show() {
    const cached = cachedInsights(session.range, session.contextId);
    if (cached) data = cached;
    void load({ silent: cached !== null });
  }

  function pickRange(next: InsightsRange) {
    session.range = next;
    show();
  }

  function pickContext(next: number | null) {
    session.contextId = next;
    show();
  }

  /** The button that cleared the group is gone, so the keyboard goes to the one next to it. */
  async function clearContext() {
    pickContext(null);
    await tick();
    page?.querySelector<HTMLElement>('.back, .head button')?.focus({ preventScroll: true });
  }

  /** The nearest scrolling parent, so each screen starts at its top. */
  function scrollTop() {
    for (let node = page?.parentElement; node; node = node.parentElement) if (node.scrollTop > 0) node.scrollTop = 0;
  }

  /**
   * A detail screen comes in from the right, and going back comes in from the left. The screen that
   * leaves is gone at once: two of them on screen together is what made Linux drop frames here.
   */
  const SCREEN_PX = 28;
  const enter = (node: HTMLElement) => pageSwap(node, { axis: 'x', distance: (session.tab ? 1 : -1) * motionPx(SCREEN_PX), duration: MOTION_MS.panel });

  async function open(tab: InsightsTab) {
    session.tab = tab;
    await tick();
    page?.querySelector<HTMLElement>('.back')?.focus({ preventScroll: true });
  }

  async function back() {
    const from = session.tab;
    session.tab = null;
    await tick();
    page?.querySelector<HTMLElement>(`[data-insight="${from}"]`)?.focus();
  }

  $effect(() => {
    void session.tab;
    if (!phone.on) void tick().then(scrollTop);
  });

  // The phone layout keeps this page mounted, so it catches up when someone comes back to it.
  const onScreen = $derived(!phone.on || currentTab() === 'insights');
  let wasOnScreen = true;
  $effect(() => {
    const now = onScreen;
    if (now && !wasOnScreen) untrack(() => void load({ silent: data !== null }));
    wasOnScreen = now;
  });
  const PHONE_RANGES: { value: InsightsRange; label: string }[] = [{ value: 7, label: 'Week' }, { value: 30, label: 'Month' }, { value: 90, label: '90 days' }, { value: 0, label: 'All' }];

  const contextName = (id: number) => {
    const context = contexts.find((entry) => entry.id === id);
    return context && !context.is_everywhere ? context.name : null;
  };

  async function loadPricing() {
    try {
      const snapshot = await invoke<PricingSnapshot>('get_insights_pricing');
      rememberPricing(snapshot);
      if (mounted) pricing = snapshot;
    } catch (err) {
      console.warn('OpenRouter pricing refresh failed:', err);
    }
  }

  watchHistoryChanges();
  let seen = { ...historyChanges };
  $effect(() => {
    const now = { ...historyChanges };
    if (now.count === seen.count) return;
    if (now.deletions !== seen.deletions) data = null;
    seen = now;
    untrack(() => void load({ silent: data !== null }));
  });

  onMount(() => {
    mounted = true;
    void refreshGithub();
    void loadContexts();
    void load({ silent: data !== null });
    void loadPricing();
    const poll = startPolling(async () => { if (onScreen) await load({ silent: true }); }, 60_000, { immediate: false });
    let unlisten: (() => void) | undefined;
    listen('verenu:transcribed', () => { if (!document.hidden) poll.request(); })
      .then((cleanup) => {
        if (!mounted) cleanup();
        else unlisten = cleanup;
      })
      .catch(() => {});
    return () => {
      mounted = false;
      session.tab = null;
      unlisten?.();
      poll.stop();
    };
  });
</script>

<svelte:window onkeydown={(event) => { if (event.key === 'Escape' && !phone.on && session.tab && !event.defaultPrevented && !document.querySelector('[aria-modal="true"]')) void back(); }} />

{#snippet ranges()}
  <div class="dock-seg"><Segmented value={session.range} options={PHONE_RANGES} label="Date range" onchange={(range) => { haptic('tick'); pickRange(range); }} /></div>
{/snippet}

{#snippet notes()}
  {#if githubState.username && (github?.warning || githubState.error)}
    <p class="github-warning" role="status">{github?.warning || githubState.error}</p>
  {/if}

  {#if status === 'error'}
    <div class="failed">
      <Callout severity="error" title="Could not load insights" action={{ label: 'Try again', onclick: () => void load() }}>
        {error}{data ? ' These figures are from the last time it worked.' : ''}
      </Callout>
    </div>
  {/if}
{/snippet}

{#snippet screen(tab: InsightsTab, loaded: InsightsPayload)}
  {#if tab === 'habits'}<HabitsTab data={loaded} />
  {:else if tab === 'places'}<PlacesTab data={loaded} {contexts} {placeName} oncontext={pickContext} />
  {:else if tab === 'words'}<WordsTab data={loaded} {contextName} onadded={() => void load({ silent: true })} />
  {:else}<SpeedTab data={loaded} {pricing} />{/if}
{/snippet}

{#if phone.on}
  <PhoneStack tab="insights" page={session.tab} rootTools={ranges} pageTools={ranges} onclose={() => { session.tab = null; }}>
    {#snippet root()}
      <div class="insights ph-page">
        <h1 class="sr-only">Insights</h1>
        {@render notes()}
        {#if data && !(never && !github)}
          <div class="results" class:refreshing={status === 'loading'} aria-busy={status === 'loading'}>
            <PhoneInsights {data} {pricing} metric={session.metric} {github} {rangeText} {placeName} {contexts} {activeContext}
              onmetric={(metric) => (session.metric = metric)} onopen={(tab) => { haptic('light'); session.tab = tab; }} oncontext={pickContext} />
          </div>
        {:else if data}
          <p class="ph-title">Insights</p>
          <p class="ph-empty">{activeContext ? `Nothing dictated in ${activeContext.name} yet.` : 'Your first dictation starts this page. Tap the Verenu pill above your keyboard and say something.'}</p>
          {#if activeContext}<button type="button" class="ph-btn" onclick={clearContext}>Show all context groups</button>{/if}
        {/if}
      </div>
    {/snippet}
    {#snippet detail(tab: InsightsTab)}
      <div class="insights ph-page">
        <header class="ph-head"><h1 class="ph-title">{TAB_TITLES[tab]}</h1></header>
        {@render notes()}
        {#if data}<div class="results" class:refreshing={status === 'loading'} aria-busy={status === 'loading'}>{@render screen(tab, data)}</div>{/if}
      </div>
    {/snippet}
  </PhoneStack>
{:else}
<div class="insights" bind:this={page}>
  <header class="head">
    <div class="head-title">
      {#key session.tab}
        {#if session.tab}
          <button type="button" class="back" aria-label="Back to Insights" onclick={back}><Icon name="chevronLeft" size={18} /></button>
        {/if}
        <h1 class="ui-page-title page-h" in:enter>{session.tab ? TAB_TITLES[session.tab] : 'Insights'}</h1>
      {/key}
      {#if activeContext}
        <button type="button" class="filter" aria-label="Show every context group, not only {activeContext.name}" onclick={clearContext}><span>{activeContext.name}</span><Icon name="close" size={12} /></button>
      {/if}
    </div>
    <CompactSelect value={session.range} options={RANGE_OPTIONS} label="Date range" onchange={pickRange}
      second={contexts.length > 1 ? { label: 'Context group', value: session.contextId ?? 0, options: groupOptions, onchange: (id) => pickContext(id || null) } : undefined} />
  </header>

  {@render notes()}

  {#if !data}
    {#if status === 'loading'}
      <div class="placeholder" aria-busy="true" aria-label="Loading insights">
        <span class="line"></span><span class="block"></span>
      </div>
    {/if}
  {:else if never && !github}
    <div>
      {#if activeContext}
        <EmptyState icon="trend" title="Nothing dictated in {activeContext.name} yet">
          {#snippet actions()}<button type="button" class="btn-ghost" onclick={clearContext}>Show all context groups</button>{/snippet}
        </EmptyState>
      {:else}
        <EmptyState icon="trend" title="Your first dictation starts this page" description={isAndroid ? 'Tap the Verenu pill above your keyboard and say something.' : 'Hold your shortcut and say something.'} />
      {/if}
    </div>
  {:else}
    <div class="results" class:refreshing={status === 'loading'} aria-busy={status === 'loading'}>
      {#key session.tab}
        <div class="screen" in:enter>
          {#if session.tab}{@render screen(session.tab, data)}
          {:else}<Overview {data} {rows} metric={session.metric} {github} {rangeText} onmetric={(metric) => (session.metric = metric)} onopen={open} />{/if}
        </div>
      {/key}
    </div>
  {/if}
</div>
{/if}

<style>
  .insights { position: relative; width: min(100%, var(--page-column)); min-width: 0; margin-inline: auto; padding: var(--page-pad-y) var(--page-pad-x) 48px; container: insights / inline-size; }
  .head { display: flex; align-items: center; justify-content: space-between; gap: var(--s-4); margin: var(--native-chrome-below-clearance, 0px) 0 var(--s-8); }
  /* The menu is taller than the title, and must not push it lower than on the other pages. */
  .head > :global(.compact-select) { margin-block: -8px; }
  .head-title { display: flex; align-items: center; gap: var(--s-3); min-width: 0; }
  .back { display: grid; place-items: center; width: 28px; height: 28px; margin: 0 -4px 0 -8px; padding: 0; border: 0; border-radius: var(--r-sm); background: transparent; color: var(--ink-mute); cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  @media (hover: hover) { .back:hover { background: var(--control-hover); color: var(--ink-strong); } .filter:hover { background: var(--control-active); } }
  .back:focus-visible, .filter:focus-visible { outline: 2px solid var(--focus); outline-offset: 0; }
  .filter { display: inline-flex; align-items: center; gap: 6px; min-width: 0; height: 24px; padding: 0 8px; border: 0; border-radius: var(--r-xs); background: var(--control-hover); color: var(--ink-soft); font: inherit; font-size: var(--fs-small); cursor: pointer; }
  .filter span { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .filter :global(svg) { flex: 0 0 auto; }
  .head h1 { flex: 0 0 auto; }

  .github-warning { margin: calc(var(--s-3) * -1) 0 var(--s-5); color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.5; }
  .failed { margin-bottom: var(--s-5); }

  .results { transition: opacity var(--ui-duration-base) var(--ui-ease-out); }
  /* Another range is on its way. The old figures stay readable until it lands. */
  .results.refreshing { opacity: 0.55; transition-delay: 120ms; }

  /* Detail screens are plain sections with space between them, not boxes. */
  .insights :global(.block + .block), .insights :global(.pair + .block), .insights :global(.block + .pair) { margin-top: 44px; }
  .insights :global(.block > h2) { margin: 0 0 var(--s-5); color: var(--ink-strong); font-size: var(--fs-lead); font-weight: 600; }
  .insights :global(.block > h2.sr) { position: absolute; width: 1px; height: 1px; margin: 0; overflow: hidden; clip-path: inset(50%); }
  .insights :global(.pair) { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 44px 56px; }
  .insights :global(.pair > .block) { min-width: 0; margin: 0; }
  .insights :global(.note) { margin: var(--s-3) 0 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.5; }
  .insights :global(.block > h2 + .note) { margin: calc(-1 * var(--s-4)) 0 0; }

  /* Ranked bars, shared by every tab. */
  .insights :global(.rank-track) { position: relative; display: block; height: 6px; overflow: hidden; border-radius: 3px; }
  .insights :global(.rank-track > span) { position: absolute; top: 0; bottom: 0; left: 0; min-width: 6px; border-radius: 3px; background: var(--line-strong); }
  .insights :global(.rank-track > .strong) { background: var(--voice); }

  .insights :global(.rank-table) { width: 100%; border-collapse: collapse; table-layout: auto; font-size: var(--fs-body); }
  .insights :global(.rank-table th), .insights :global(.rank-table td) { padding: 11px 0 11px var(--s-5); border-top: 1px solid var(--line-soft); font-weight: 400; vertical-align: middle; }
  .insights :global(.rank-table th:first-child) { width: 100%; max-width: 0; padding-left: 0; text-align: left; }
  .insights :global(.rank-table tbody th) { color: var(--ink-strong); }
  .insights :global(.rank-table tr:first-child > *) { border-top: 0; }
  .insights :global(.rank-table .rank-track) { margin-top: 7px; }
  .insights :global(.rank-table td.num) { color: var(--ink-soft); }
  .insights :global(.rank-table .num) { font-variant-numeric: tabular-nums; text-align: right; white-space: nowrap; }
  .insights :global(.rank-table .strong) { font-weight: 600; }
  .insights :global(.rank-table td.strong) { color: var(--ink-strong); }

  .insights :global(.figure-row) { display: grid; grid-template-columns: repeat(auto-fit, minmax(150px, 1fr)); gap: var(--s-4) var(--s-6); margin: var(--s-5) 0 0; }
  .insights :global(.figure-row > div) { min-width: 0; }
  .insights :global(.figure-row dt) { color: var(--ink-mute); font-size: var(--fs-small); }
  .insights :global(.figure-row dd) { display: flex; flex-wrap: wrap; align-items: baseline; gap: 0 6px; margin: 1px 0 0; color: var(--ink-strong); font-size: var(--fs-heading); font-weight: 600; line-height: 1.4; }
  .insights :global(.figure-row.big dd) { font-size: var(--fs-title); }
  .insights :global(.figure-row small) { color: var(--ink-mute); font-size: var(--fs-small); font-weight: 400; letter-spacing: 0; }

  .placeholder { display: grid; gap: var(--s-3); animation: placeholder-in 240ms 150ms var(--ui-ease-out) both; }
  .placeholder span { border-radius: var(--r-sm); background: var(--paper-3); }
  .placeholder .line { width: min(100%, 360px); height: 40px; }
  .placeholder .block { height: 320px; margin-top: var(--s-3); border-radius: var(--r-md); }
  @keyframes placeholder-in { from { opacity: 0; } to { opacity: 0.6; } }

  @container insights (max-width: 620px) { .insights :global(.pair) { grid-template-columns: minmax(0, 1fr); } }
  @container insights (max-width: 520px) {
    /* The chosen group gets its own line, so the title keeps to one. */
    .head { display: grid; grid-template-columns: auto minmax(0, 1fr) auto; gap: 0; margin-bottom: var(--s-6); }
    .head-title { display: contents; }
    .head h1 { grid-column: 2; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .head > :global(.compact-select) { grid-column: 3; grid-row: 1; margin-left: var(--s-3); }
    .back { margin-right: var(--s-2); }
    .filter { grid-row: 2; grid-column: 1 / -1; justify-self: start; max-width: 100%; height: 32px; margin-top: var(--s-3); }
    .insights :global(.wide-only) { display: none; }
    .insights :global(.rank-table th), .insights :global(.rank-table td) { padding-left: var(--s-3); }
  }
</style>
