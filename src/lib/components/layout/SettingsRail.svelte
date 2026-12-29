<script lang="ts">
  import { appStore } from '../../stores';
  import { contextsStore } from '../../contextsStore.svelte';
  import { currentProblems } from '../../dictationHealthStore.svelte';
  import { icons } from '../../icons';
  import Icon from '../Icon.svelte';
  import { isMac, isWindows } from '../../platform';
  import { MOTION_MS, MOTION_PX, SETTINGS_SECTION_ORDER, directionFromOrder, motionMs, motionPx, travel } from '../../motion';
  import { settingsPage, visibleSettingsSections, type SettingsSectionId } from '../../settingsSections';
  import {
    requestSettingsSearchNavigation,
    searchReason,
    searchSettings,
    searchStarts,
    type SettingsSearchEntry,
  } from '../../settingsSearch.svelte';
  import { cubicOut, quartOut } from 'svelte/easing';
  import { splitWords } from '../../searchMatch';
  import Highlight from '../Highlight.svelte';
  import { tick, untrack } from 'svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import { keepOrder } from '../../keepOrder';
  import { fly } from 'svelte/transition';

  const settingsGroups = $derived(
    visibleSettingsSections({ isMac, devMode: appStore.devModeEnabled, legacyMode: appStore.legacyFeaturesEnabled })
  );

  const page = $derived(settingsPage(appStore.settingsSection));

  const problem = $derived(currentProblems()[0]?.level ?? null);

  type RailEntry =
    | { kind: 'label'; key: string; label: string }
    | { kind: 'section'; key: string; id: SettingsSectionId; label: string; icon: keyof typeof icons };

  /** Few people make sub-apps, so the page joins the list with the first one. Search and links always reach it. */
  const listed = (id: SettingsSectionId) => id !== 'subapps' || page === id || contextsStore.subApps.length > 0;

  const settingsEntries = $derived<RailEntry[]>(
    settingsGroups.flatMap((group) => [
      { kind: 'label' as const, key: `label:${group.group}`, label: group.group },
      ...group.items.filter((item) => listed(item.id)).map((item) => ({
        kind: 'section' as const,
        key: `section:${item.id}`,
        id: item.id,
        label: item.label,
        icon: item.icon,
      })),
    ])
  );

  /** The list and the results trade places the way pages do: the old one is gone, the new one settles. */
  const swap = (node: Element) => fly(node, { y: motionPx(MOTION_PX.nudge), opacity: 0.3, duration: motionMs(MOTION_MS.base), easing: quartOut });

  let settingsQuery = $state('');
  /** The narrow rail has no room for a search, so it goes back to the list and keeps what was typed. */
  const narrow = new MediaQuery('(max-width: 720px)');
  const settingsSearchResults = $derived(
    searchSettings(
      settingsQuery,
      settingsGroups.flatMap((group) => group.items.map((item) => item.id)),
    ),
  );
  const settingsSearchGroups = $derived.by(() => {
    const resultsBySection = new Map<SettingsSectionId, SettingsSearchEntry[]>();
    for (const result of settingsSearchResults) {
      const results = resultsBySection.get(result.section) ?? [];
      results.push(result);
      resultsBySection.set(result.section, results);
    }

    // Sections follow their best match, so the likeliest setting is always at the top.
    const items = settingsGroups.flatMap((group) => group.items);
    return [...resultsBySection].flatMap(([id, results]) => {
      const item = items.find((candidate) => candidate.id === id);
      return item ? [{ section: item, results }] : [];
    });
  });

  const starts = $derived(searchStarts(settingsQuery));
  /** In the order they are listed, which is what the arrow keys follow. */
  const listedResults = $derived(settingsSearchGroups.flatMap((group) => group.results));
  /** Two results can share a name, and then only the second line tells them apart. */
  const sharedNames = $derived(new Set(listedResults.map((entry) => entry.label).filter((label, i, all) => all.indexOf(label) !== i)));
  /** The one Enter opens: the best match until the arrow keys or the pointer pick another. */
  let picked = $state<string | null>(null);
  const chosen = $derived(listedResults.find((entry) => entry.id === picked) ?? listedResults[0] ?? null);

  let resultsEl = $state<HTMLElement | null>(null);
  let sliding: Animation[] = [];
  const SLIDE_PX = 96;

  function resultsDrawn(): Map<string, HTMLElement> {
    return new Map([...(resultsEl?.querySelectorAll<HTMLElement>('[data-found]') ?? [])].map((node) => [node.dataset.found!, node]));
  }

  /** Results that keep their order slide to their new place. The rest fades in where it belongs, so nothing crosses. */
  $effect.pre(() => {
    void settingsSearchGroups;
    const before = new Map([...untrack(resultsDrawn)].map(([key, node]) => [key, { top: node.getBoundingClientRect().top, opacity: Number(getComputedStyle(node).opacity) }]));
    if (!before.size) return;
    void tick().then(() => {
      for (const animation of sliding) animation.cancel();
      const after = resultsDrawn();
      const kept = keepOrder([...before.keys()], [...after.keys()]);
      const moved = [...after].map(([key, node]) => ({ node, opacity: before.get(key)?.opacity ?? 0, by: kept.has(key) ? before.get(key)!.top - node.getBoundingClientRect().top : null }));
      const still = moved.every(({ by }) => by === null || Math.abs(by) < 1);
      sliding = moved.flatMap(({ node, by, opacity }) => {
        if (by === null) return node.animate([{ opacity: 0 }, { opacity: 1 }], { duration: motionMs(MOTION_MS.base), delay: still ? 0 : motionMs(MOTION_MS.fast), easing: 'ease-out', fill: 'backwards' });
        if (Math.abs(by) < 1 && opacity === 1) return [];
        // One that was still fading in goes on from there. One from far away shows only the last bit of its way.
        const near = Math.max(-SLIDE_PX, Math.min(SLIDE_PX, by));
        return node.animate([{ transform: `translateY(${motionPx(near)}px)`, opacity: near === by ? opacity : Math.min(opacity, 0.3) }, { transform: 'none', opacity: 1 }], { duration: motionMs(MOTION_MS.base), easing: 'cubic-bezier(0.25, 1, 0.5, 1)' });
      });
    });
  });

  function goToSection(id: SettingsSectionId) {
    if (id === page) return;
    appStore.settingsAnimDir = directionFromOrder(
      appStore.settingsSection,
      id,
      SETTINGS_SECTION_ORDER
    );
    appStore.settingsSection = id;
  }

  function openSettingsSearchResult(result: SettingsSearchEntry) {
    goToSection(result.section);
    requestSettingsSearchNavigation(result);
    settingsQuery = '';
  }

  /** The field keeps the focus. The arrow keys move the highlight, and Enter opens what it is on. */
  function onSettingsSearchKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape' && settingsQuery) {
      event.preventDefault();
      event.stopPropagation();
      settingsQuery = '';
      return;
    }
    if (!chosen) return;
    const step = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0;
    if (event.key === 'Enter') openSettingsSearchResult(chosen);
    else if (step) {
      picked = listedResults[Math.max(0, Math.min(listedResults.length - 1, listedResults.indexOf(chosen) + step))].id;
      void tick().then(() => railEl?.querySelector('.settings-search-result.chosen')?.scrollIntoView({ block: 'nearest' }));
    } else return;
    event.preventDefault();
  }

  let railEl = $state<HTMLElement | null>(null);
  let searchEl = $state<HTMLInputElement | null>(null);
</script>

<!-- Sidebar.svelte mounts this while settings is open and animates it in and out as one piece. -->
<div class="settings-rail" class:settings-rail-windows={isWindows} bind:this={railEl}>
  <div class="settings-rail-content">
    <div class="settings-search">
      <Icon name="search" />
      <input
        type="search"
        bind:this={searchEl}
        bind:value={settingsQuery}
        placeholder="Search settings"
        aria-label="Search settings"
        aria-controls={settingsQuery.trim() ? 'settings-search-results' : undefined}
        aria-activedescendant={settingsQuery.trim() && chosen ? `found-${chosen.id}` : undefined}
        oninput={() => (picked = null)}
        onkeydown={onSettingsSearchKeydown}
      />
      {#if settingsQuery}
        <button
          type="button"
          class="settings-search-clear"
          aria-label="Clear settings search"
          onclick={() => { settingsQuery = ''; searchEl?.focus(); }}
          in:fly={{ x: motionPx(3), duration: motionMs(MOTION_MS.fast), easing: cubicOut }}
          out:fly={{ x: motionPx(3), duration: motionMs(120), easing: cubicOut }}
        ><Icon name="close" size={12} /></button>
      {/if}
    </div>
    {#if settingsQuery.trim() && !narrow.current}
      <p class="sr" role="status">{listedResults.length === 1 ? '1 setting found' : `${listedResults.length} settings found`}</p>
      <div class="settings-search-results scroll-styled" id="settings-search-results" role="listbox" aria-label="Settings found" bind:this={resultsEl} in:swap>
        {#each settingsSearchGroups as group (group.section.id)}
          <div class="settings-search-group" role="group" aria-label={group.section.label}>
            <div class="settings-search-section" data-found="section-{group.section.id}" aria-hidden="true"><Icon name={group.section.icon} size={13} />{group.section.label}</div>
            {#each group.results as result (result.id)}
              {@const reason = searchReason(result, starts) || (sharedNames.has(result.label) ? result.description : '')}
              <!-- The pointer picks only when it moves, so a list that shifts under it changes nothing. -->
              <button
                type="button"
                role="option"
                id="found-{result.id}"
                tabindex="-1"
                class="settings-search-result"
                class:chosen={chosen?.id === result.id}
                aria-selected={chosen?.id === result.id}
                title={result.description}
                onpointermove={() => (picked = result.id)}
                data-found={result.id}
                onclick={() => openSettingsSearchResult(result)}
              >
                {#if chosen?.id === result.id}<i class="rail-pill" use:travel={'settings-search'}></i>{/if}
                <span class="settings-search-result-title"><Highlight parts={splitWords(result.label, starts)} /></span>
                {#if reason}<span class="settings-search-result-reason"><Highlight parts={splitWords(reason, starts)} /></span>{/if}
              </button>
            {/each}
          </div>
        {/each}
        {#if settingsSearchResults.length === 0}
          <p class="settings-search-empty" in:swap>Nothing matches <b>{settingsQuery.trim()}</b></p>
        {/if}
      </div>
    {:else}
      <div class="rail-list rail-list-settings" in:swap>
        {#each settingsEntries as entry (entry.key)}
          {#if entry.kind === 'label'}
            <div class="settings-section-label">{entry.label}</div>
          {:else}
            <button
              type="button"
              class="settings-nav-item"
              class:active={page === entry.id}
              data-debug-id={`settings.${entry.id}`}
              title={entry.label}
              aria-label={narrow.current ? entry.label : undefined}
              onclick={() => goToSection(entry.id)}
            >
              {#if page === entry.id}<i class="rail-pill" use:travel={'settings-rail'}></i>{/if}
              <Icon name={entry.icon} />
              <span>{entry.label}</span>
              {#if entry.id === 'models' && problem}
                <span class="ui-dot rail-dot" class:ui-dot--bad={problem === 'blocked'} class:ui-dot--warn={problem === 'warning'} role="img" aria-label={problem === 'blocked' ? 'Dictation is not working' : 'Needs a look'}></span>
              {/if}
            </button>
          {/if}
        {/each}
      </div>
    {/if}
  </div>
</div>

<style>
  .settings-rail {
    min-width: 0;
    padding: 14px 8px 4px;
    position: relative;
  }

  .rail-list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  .settings-rail-content {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
    position: relative;
  }

  .settings-search {
    background: var(--sidebar-bg);
    align-items: center;
    display: flex;
    gap: 10px;
    min-height: 32px;
    padding: 0 9px;
    border: 1px solid var(--line);
    border-radius: var(--r-sm);
    color: var(--ink-faint);
    transition:
      border-color var(--ui-duration-fast) var(--ui-ease-out),
      color var(--ui-duration-fast) var(--ui-ease-out);
  }

  .settings-search:focus-within {
    border-color: var(--line-strong);
    color: var(--ink-mute);
  }

  .settings-search input {
    background: transparent;
    border: 0;
    color: var(--ink);
    flex: 1;
    font: 13px var(--sans);
    min-width: 0;
    outline: 0;
  }

  .settings-search input::placeholder { color: var(--ink-faint); }

  .settings-search input::-webkit-search-cancel-button,
  .settings-search input::-webkit-search-decoration {
    appearance: none;
    -webkit-appearance: none;
  }

  .settings-search input::-ms-clear { display: none; }

  .settings-search-clear {
    background: transparent;
    border: 0;
    color: var(--ink-mute);
    cursor: pointer;
    font-size: 16px;
    line-height: 1;
    padding: 0 1px;
    transition:
      color var(--ui-duration-fast) var(--ui-ease-out),
      transform var(--ui-duration-fast) var(--ui-ease-out);
  }

  .settings-search-clear:hover { color: var(--ink); }
  .settings-search-clear:active { transform: scale(0.9); }

  .settings-search-empty {
    color: var(--ink-mute);
    font-size: var(--fs-caption);
    margin: 6px 10px;
  }

  .settings-search-empty b { color: var(--ink); font-weight: 550; overflow-wrap: anywhere; }

  /* One layer for the whole list, so the highlight travels under every name it passes. */
  .settings-search-results {
    position: relative;
    isolation: isolate;
    display: flex;
    flex-direction: column;
    gap: 14px;
    max-height: calc(100vh - 190px);
    overflow-y: auto;
    padding-bottom: 8px;
  }

  .settings-search-group {
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  .settings-search-section {
    align-items: center;
    color: var(--ink-mute);
    display: flex;
    font-size: var(--fs-caption);
    font-weight: 500;
    gap: 7px;
    padding: 2px 10px 4px;
  }

  .settings-search-result {
    position: relative;
    width: 100%;
    border: 0;
    border-radius: var(--r-sm);
    background: transparent;
    color: var(--ink-soft);
    cursor: pointer;
    display: flex;
    flex-direction: column;
    gap: 1px;
    padding: 6px 10px;
    text-align: left;
    transition: color var(--ui-duration-fast) var(--ui-ease-out);
  }
  .settings-search-result.chosen { color: var(--ink); }

  .settings-search-result-title {
    font-size: 13px;
    font-weight: 500;
    line-height: 1.4;
  }

  .settings-search-result-reason {
    color: var(--ink-mute);
    font-size: var(--fs-caption);
    line-height: 1.4;
    text-wrap: pretty;
  }

  .sr { position: absolute; width: 1px; height: 1px; margin: 0; overflow: hidden; clip-path: inset(50%); }

  /* The same highlight as the app's own rail. */
  .rail-pill {
    position: absolute;
    z-index: -1;
    inset: 0;
    border-radius: var(--r-sm);
    background: var(--control-active);
    pointer-events: none;
  }

  .settings-nav-item {
    border: 0;
    background: transparent;
    display: flex;
    align-items: center;
    gap: 10px;
    height: 30px;
    padding: 0 10px;
    border-radius: var(--r-sm);
    color: var(--ink-soft);
    cursor: pointer;
    font-size: 13px;
    font-weight: 450;
    line-height: 20px;
    user-select: none;
    position: relative;
    text-align: left;
    width: 100%;
    transition: background-color var(--ui-duration-press) var(--ui-ease-out);
  }

  .settings-nav-item :global(svg) { color: var(--ink-mute); }

  .settings-nav-item:hover { color: var(--ink-strong); background: var(--control-hover); }

  .settings-nav-item:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: -2px;
  }

  .rail-dot { margin-left: auto; }

  .settings-nav-item.active {
    background: transparent;
    color: var(--ink);
    font-weight: 550;
  }
  .settings-nav-item.active :global(svg) { color: var(--ink); }

  .settings-section-label {
    font-family: var(--sans);
    font-size: var(--fs-caption);
    font-weight: 500;
    color: var(--ink-mute);
    padding: 8px 10px 3px;
  }


  @media (max-width: 720px) {
    .settings-rail { padding-inline: 7px; }
    .settings-search,
    .settings-search-results,
    .settings-section-label,
    .settings-nav-item > span { display: none; }
    .settings-nav-item { justify-content: center; gap: 0; padding-inline: 0; }
  }
</style>
