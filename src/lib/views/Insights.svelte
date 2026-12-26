<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { invoke, listen } from '../tauri';
  import { startPolling } from '../polling';
  import { listenForSyncCompletion } from '../syncStore.svelte';
  import { formatIpcError } from '../stores';
  import { normalizeExe } from '../appMappings';
  import { reducedMotionEnabled } from '../motion';
  import { isAndroid } from '../platform';
  import { contextsStore, loadContexts, orderedContexts } from '../contextsStore.svelte';
  import { githubState, refreshGithub } from '../githubStore.svelte';
  import Callout from '../components/Callout.svelte';
  import CompactSelect from '../components/CompactSelect.svelte';
  import EmptyState from '../components/EmptyState.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import Segmented from '../components/Segmented.svelte';
  import Tabs from '../components/Tabs.svelte';
  import { formatAppLabel } from './home/helpers';
  import ActivityChart from './insights/ActivityChart.svelte';
  import CostTab from './insights/CostTab.svelte';
  import HabitsTab from './insights/HabitsTab.svelte';
  import KeyFigures from './insights/KeyFigures.svelte';
  import Noticed from './insights/Noticed.svelte';
  import PlacesTab from './insights/PlacesTab.svelte';
  import Recap from './insights/Recap.svelte';
  import SpeedTab from './insights/SpeedTab.svelte';
  import WordsTab from './insights/WordsTab.svelte';
  import YearCalendar from './insights/YearCalendar.svelte';
  import type { PricingSnapshot } from './insights/pricing';
  import { cachedInsights, cachedPricing, insightsSession as session, rememberInsights, rememberPricing } from './insights/session.svelte';
  import { pickFacts, type Fact, type InsightsTab } from './insights/story';
  import { EMPTY_INSIGHTS, RANGE_OPTIONS, type InsightsPayload, type InsightsPlace, type InsightsRange } from './insights/types';

  const TABS: { value: InsightsTab; label: string }[] = [
    { value: 'habits', label: 'Habits' },
    { value: 'places', label: 'Places' },
    { value: 'words', label: 'Wording' },
    { value: 'speed', label: 'Speed' },
    { value: 'cost', label: 'Cost' },
  ];

  // Whatever was here last time is on screen in the first frame, then refreshed behind it.
  let data = $state.raw<InsightsPayload | null>(untrack(() => cachedInsights(session.range, session.contextId)));
  let pricing = $state.raw<PricingSnapshot | null>(cachedPricing());
  let status = $state<'loading' | 'loaded' | 'error'>('loading');
  let error = $state('');
  let explore = $state<HTMLElement | null>(null);

  let fetchToken = 0;
  let mounted = false;

  const contexts = $derived(orderedContexts(contextsStore.contexts));
  const activeContext = $derived(contexts.find((context) => context.id === session.contextId) ?? null);
  const contextOptions = $derived([
    { value: 0, label: 'All context groups' },
    ...contexts.map((context) => ({ value: context.id, label: context.name })),
  ]);
  const rangeText = $derived(data && data.range_days > 0 ? `the last ${data.range_days} days` : 'all your history');
  const never = $derived(data !== null && data.totals.total_words === 0 && data.totals.total_transcriptions === 0);
  const quiet = $derived(data !== null && data.totals.total_transcriptions === 0);
  const github = $derived(githubState.snapshot);

  const appNames = $derived(new Map(contextsStore.targets.map((target) => [normalizeExe(target.executable).replace(/\.exe$/, ''), target.app_name])));
  function placeName(name: string, kind: InsightsPlace['kind']): string {
    if (kind === 'site') return name;
    return appNames.get(normalizeExe(name).replace(/\.exe$/, '')) || formatAppLabel(name);
  }

  const facts = $derived(data && !quiet
    ? pickFacts(data, { placeName, before: data.range_days > 0 ? `the ${data.range_days} days before` : null })
    : []);

  // A context group can be deleted while it is selected here.
  $effect(() => {
    if (session.contextId === null || contexts.length === 0) return;
    if (!contexts.some((context) => context.id === session.contextId)) untrack(() => pickContext(0));
  });

  async function load(opts?: { silent?: boolean }) {
    const token = ++fetchToken;
    const { range, contextId } = session;
    if (!opts?.silent) {
      status = 'loading';
      error = '';
    }
    try {
      const payload = await invoke<InsightsPayload>('get_insights', { days: range, contextId });
      if (!mounted || token !== fetchToken) return;
      data = { ...EMPTY_INSIGHTS, ...payload };
      rememberInsights(range, contextId, data);
      status = 'loaded';
      error = '';
    } catch (err) {
      if (!mounted || token !== fetchToken) return;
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

  function pickContext(next: number) {
    session.contextId = next === 0 ? null : next;
    show();
  }

  const behavior = (): ScrollBehavior => (reducedMotionEnabled() ? 'auto' : 'smooth');

  function openContext(id: number) {
    pickContext(id);
    document.getElementById('insights-top')?.scrollIntoView({ block: 'end', behavior: behavior() });
  }

  function openFact(fact: Fact) {
    session.tab = fact.tab;
    explore?.scrollIntoView({ block: 'start', behavior: behavior() });
  }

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

  onMount(() => {
    mounted = true;
    void refreshGithub();
    void loadContexts();
    void load({ silent: data !== null });
    void loadPricing();
    const poll = startPolling(() => load({ silent: true }), 60_000, { immediate: false });
    let unlisten: (() => void) | undefined;
    let unlistenSync: (() => void) | undefined;
    listenForSyncCompletion(() => poll.request())
      .then((cleanup) => {
        if (!mounted) cleanup();
        else unlistenSync = cleanup;
      })
      .catch(() => {});
    listen('verenu:transcribed', () => { if (!document.hidden) poll.request(); })
      .then((cleanup) => {
        if (!mounted) cleanup();
        else unlisten = cleanup;
      })
      .catch(() => {});
    return () => {
      mounted = false;
      unlisten?.();
      unlistenSync?.();
      poll.stop();
    };
  });
</script>

<div class="insights">
  <span id="insights-top"></span>
  <PageHeader title="Insights" titleClass="page-h" description="Worked out on this device, from your own dictations.">
    {#snippet actions()}
      {#if contexts.length > 1}
        <CompactSelect value={session.contextId ?? 0} options={contextOptions} label="Context group" align="start" onchange={pickContext} />
      {/if}
      <Segmented value={session.range} options={RANGE_OPTIONS} label="Date range" onchange={pickRange} />
    {/snippet}
  </PageHeader>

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

  {#if !data}
    {#if status === 'loading'}
      <div class="placeholder" aria-busy="true" aria-label="Loading insights">
        <span class="line"></span><span class="line short"></span><span class="block"></span>
      </div>
    {/if}
  {:else if never && !github}
    <div class="ui-card">
      {#if activeContext}
        <EmptyState icon="trend" title="Nothing dictated in {activeContext.name} yet" description="Words show up here once you dictate in an app or site that belongs to this group.">
          {#snippet actions()}<button type="button" class="btn-ghost" onclick={() => pickContext(0)}>Show all context groups</button>{/snippet}
        </EmptyState>
      {:else}
        <EmptyState icon="trend" title="Your first dictation starts this page" description={isAndroid ? 'Tap the Verenu pill above your keyboard and say something. Your pace, habits, and records build up here.' : 'Hold your shortcut and say something. Your pace, habits, and records build up here.'} />
      {/if}
    </div>
  {:else}
    <div class="results" class:refreshing={status === 'loading'} aria-busy={status === 'loading'}>
      <Recap {data} contextName={data.context_id === null ? null : contextName(data.context_id) ?? 'apps without a group'} />

      {#if quiet}
        {#if github}
          <div class="ui-card"><ActivityChart daily={data.daily} metric={session.metric} onmetric={(metric) => (session.metric = metric)} {github} {rangeText} /></div>
        {/if}
        {#if !never}
          <section class="ui-card pad" aria-labelledby="quiet-calendar-h">
            <h2 class="ui-group-title quiet-title" id="quiet-calendar-h">Your year, day by day</h2>
            <YearCalendar daily={data.streak_daily} historyStartedOn={data.history_started_on} />
          </section>
        {/if}
      {:else}
        <div class="ui-card">
          <ActivityChart daily={data.daily} metric={session.metric} onmetric={(metric) => (session.metric = metric)} {github} {rangeText} />
          <KeyFigures {data} />
        </div>

        {#if facts.length > 0}<Noticed {facts} onpick={openFact} />{/if}

        <section class="explore" bind:this={explore} aria-label="Explore">
          <Tabs value={session.tab} tabs={TABS} label="Explore" controls="insights-panel" onchange={(tab) => (session.tab = tab)} />
          <div class="panel" id="insights-panel" role="tabpanel" aria-label={TABS.find((tab) => tab.value === session.tab)?.label}>
            {#if session.tab === 'habits'}<HabitsTab {data} />
            {:else if session.tab === 'places'}<PlacesTab {data} {contexts} {placeName} oncontext={openContext} />
            {:else if session.tab === 'words'}<WordsTab {data} {contextName} onadded={() => void load({ silent: true })} />
            {:else if session.tab === 'speed'}<SpeedTab {data} />
            {:else}<CostTab {data} {pricing} />{/if}
          </div>
        </section>
      {/if}
    </div>
  {/if}
</div>

<style>
  .insights { position: relative; width: min(100%, var(--page-column)); min-width: 0; margin-inline: auto; padding: var(--page-pad-y) var(--page-pad-x) 48px; container: insights / inline-size; }
  #insights-top { position: absolute; top: 0; }
  .github-warning { margin: calc(var(--s-3) * -1) 0 var(--s-5); color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.5; }
  .failed { margin-bottom: var(--s-5); }

  .results { transition: opacity var(--ui-duration-base) var(--ui-ease-out); }
  /* Another range is on its way. The old figures stay readable until it lands. */
  .results.refreshing { opacity: 0.55; transition-delay: 120ms; }

  .explore { margin-top: var(--s-8); scroll-margin-top: var(--s-4); }
  /* Keeps the page from jumping up when a short tab follows a long one. */
  .panel { min-height: 70vh; padding-top: var(--s-5); }
  .panel > :global(* + *) { margin-top: var(--s-4); }

  .insights :global(.pad) { padding: var(--s-4) var(--s-5); }
  .quiet-title { margin-bottom: var(--s-4); }

  /* Ranked bars, shared by every tab. */
  .insights :global(.rank-track) { position: relative; display: block; height: 6px; overflow: hidden; border-radius: 0 3px 3px 0; }
  .insights :global(.rank-track > span) { position: absolute; top: 0; bottom: 0; left: 0; border-radius: 0 3px 3px 0; background: var(--line-strong); }
  .insights :global(.rank-track > .strong) { background: var(--voice); }

  .insights :global(.rank-table) { width: 100%; margin-top: var(--s-3); border-collapse: collapse; table-layout: auto; font-size: var(--fs-body); }
  .insights :global(.rank-table th), .insights :global(.rank-table td) { padding: 9px 0 9px var(--s-5); border-top: 1px solid var(--line-soft); font-weight: 400; vertical-align: middle; }
  .insights :global(.rank-table th:first-child) { width: 100%; max-width: 0; padding-left: 0; text-align: left; }
  .insights :global(.rank-table tbody th) { color: var(--ink-strong); }
  .insights :global(.rank-table thead th) { padding-block: 0 6px; border-top: 0; color: var(--ink-mute); font-size: var(--fs-small); white-space: nowrap; }
  .insights :global(.rank-table .rank-track) { margin-top: 7px; }
  .insights :global(.rank-table td.num) { color: var(--ink-soft); }
  .insights :global(.rank-table .num) { font-variant-numeric: tabular-nums; text-align: right; white-space: nowrap; }
  .insights :global(.rank-table .strong) { font-weight: 600; }
  .insights :global(.rank-table td.strong) { color: var(--ink-strong); }

  .insights :global(.figure-row) { display: grid; grid-template-columns: repeat(auto-fit, minmax(150px, 1fr)); gap: var(--s-4) var(--s-6); margin: var(--s-4) 0 0; }
  .insights :global(.figure-row > div) { min-width: 0; }
  .insights :global(.figure-row dt) { color: var(--ink-mute); font-size: var(--fs-small); }
  .insights :global(.figure-row dd) { display: flex; flex-wrap: wrap; align-items: baseline; gap: 0 6px; margin: 1px 0 0; color: var(--ink-strong); font-size: var(--fs-heading); font-weight: 600; line-height: 1.4; }
  .insights :global(.figure-row.big dd) { font-size: var(--fs-title); }
  .insights :global(.figure-row small) { color: var(--ink-mute); font-size: var(--fs-small); font-weight: 400; letter-spacing: 0; }

  .placeholder { display: grid; gap: var(--s-3); animation: placeholder-in 240ms 150ms var(--ui-ease-out) both; }
  .placeholder span { border-radius: var(--r-sm); background: var(--paper-3); }
  .placeholder .line { width: min(100%, 560px); height: 28px; }
  .placeholder .line.short { width: min(70%, 340px); }
  .placeholder .block { height: 320px; margin-top: var(--s-3); border-radius: var(--r-md); }
  @keyframes placeholder-in { from { opacity: 0; } to { opacity: 0.6; } }

  @container insights (max-width: 520px) {
    .insights :global(.pad) { padding: var(--s-4); }
    .insights :global(.wide-only) { display: none; }
    .insights :global(.rank-table th), .insights :global(.rank-table td) { padding-left: var(--s-3); }
  }
</style>
