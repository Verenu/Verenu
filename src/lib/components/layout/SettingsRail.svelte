<script lang="ts">
  import { appStore } from '../../stores';
  import { contextsStore } from '../../contextsStore.svelte';
  import { currentProblems } from '../../dictationHealthStore.svelte';
  import { icons } from '../../icons';
  import { isMac, isWindows } from '../../platform';
  import { MOTION_MS, SETTINGS_SECTION_ORDER, directionFromOrder, motionMs, motionPx } from '../../motion';
  import { settingsPage, visibleSettingsSections, type SettingsSectionId } from '../../settingsSections';
  import {
    requestSettingsSearchNavigation,
    searchSettings,
    type SettingsSearchEntry,
  } from '../../settingsSearch.svelte';
  import { cubicOut } from 'svelte/easing';
  import { fade, fly } from 'svelte/transition';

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

  let settingsQuery = $state('');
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

  function searchResultReorder(
    _node: Element,
    { from, to }: { from: DOMRect; to: DOMRect },
  ) {
    const dx = from.left - to.left;
    const dy = from.top - to.top;
    return {
      duration: motionMs(180),
      easing: cubicOut,
      css: (t: number) => {
        const u = 1 - t;
        return `transform: translate3d(${u * dx}px, ${u * dy}px, 0);`;
      },
    };
  }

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

  /** Enter opens the best match, and the arrow keys walk the list. */
  function onSettingsSearchKeydown(event: KeyboardEvent) {
    if (event.key === 'Enter' && settingsSearchGroups[0]) {
      event.preventDefault();
      openSettingsSearchResult(settingsSearchGroups[0].results[0]);
    } else if (event.key === 'ArrowDown') {
      event.preventDefault();
      railEl?.querySelector<HTMLElement>('.settings-search-result')?.focus();
    }
  }

  function onSearchResultKeydown(event: KeyboardEvent) {
    const step = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0;
    if (!step || !railEl) return;
    event.preventDefault();
    const results = [...railEl.querySelectorAll<HTMLElement>('.settings-search-result')];
    const next = results.indexOf(event.currentTarget as HTMLElement) + step;
    if (next < 0) railEl.querySelector<HTMLElement>('.settings-search input')?.focus();
    else results[Math.min(next, results.length - 1)]?.focus();
  }

  let railEl = $state<HTMLElement | null>(null);
  let pillTop = $state(0);
  let pillHeight = $state(0);
  let pillSnap = $state(true);

  $effect(() => {
    appStore.settingsSection;
    settingsEntries;
    settingsSearchResults;
    const frame = requestAnimationFrame(() => {
      const active = railEl?.querySelector<HTMLElement>('.settings-nav-item.active');
      if (!railEl || !active) return;
      const item = active.getBoundingClientRect();
      pillTop = item.top - railEl.getBoundingClientRect().top;
      pillHeight = item.height;
      requestAnimationFrame(() => { pillSnap = false; });
    });
    return () => cancelAnimationFrame(frame);
  });
</script>

<!-- Sidebar.svelte mounts this while settings is open and animates it in and out as one piece. -->
<div class="settings-rail" class:settings-rail-windows={isWindows} bind:this={railEl}>
  <div
    class="rail-pill"
    class:rail-pill-snap={pillSnap}
    class:rail-pill-hidden={Boolean(settingsQuery.trim())}
    style="top:{pillTop}px; height:{pillHeight}px"
  ></div>
  <div class="settings-rail-content" class:searching={Boolean(settingsQuery.trim())}>
    <div class="settings-search">
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><circle cx="11" cy="11" r="7"/><path d="m20 20-4-4"/></svg>
      <input type="search" bind:value={settingsQuery} placeholder="Search settings" aria-label="Search settings" onkeydown={onSettingsSearchKeydown} />
      {#if settingsQuery}
        <button
          type="button"
          class="settings-search-clear"
          aria-label="Clear settings search"
          onclick={() => settingsQuery = ''}
          in:fly={{ x: motionPx(3), duration: motionMs(MOTION_MS.fast), easing: cubicOut }}
          out:fly={{ x: motionPx(3), duration: motionMs(120), easing: cubicOut }}
        >×</button>
      {/if}
    </div>
    {#if settingsQuery.trim()}
      <div
        class="settings-search-results scroll-styled"
        aria-live="polite"
      >
        {#each settingsSearchGroups as group (group.section.id)}
          <div
            class="settings-search-group"
            animate:searchResultReorder
            in:fade={{ duration: motionMs(120) }}
            out:fade={{ duration: motionMs(120) }}
          >
            <div class="settings-search-section">{group.section.label}</div>
            {#each group.results as result (result.id)}
              <button
                type="button"
                class="settings-search-result"
                onclick={() => openSettingsSearchResult(result)}
                onkeydown={onSearchResultKeydown}
                animate:searchResultReorder
                in:fade={{ duration: motionMs(120) }}
                out:fade={{ duration: motionMs(120) }}
              >
                <span class="settings-search-result-title">{result.label}</span>
                <span class="settings-search-result-hint">{result.description}</span>
              </button>
            {/each}
          </div>
        {/each}
        {#if settingsSearchResults.length === 0}
          <p class="settings-search-empty">No matching settings</p>
        {/if}
      </div>
    {:else}
      <div class="rail-list rail-list-settings">
        {#each settingsEntries as entry (entry.key)}
          {#if entry.kind === 'label'}
            <div class="settings-section-label">{entry.label}</div>
          {:else}
            <button
              type="button"
              class="settings-nav-item"
              class:active={page === entry.id}
              data-debug-id={`settings.${entry.id}`}
              onclick={() => goToSection(entry.id)}
            >
              <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width={page === entry.id ? '2.2' : '1.6'} stroke-linecap="round" stroke-linejoin="round">{@html icons[entry.icon]}</svg>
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
    --rail-pill-ms: 300ms;
    min-width: 0;
    padding: 20px 8px 4px;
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

  .settings-rail-content.searching .rail-list-settings {
    visibility: hidden;
    pointer-events: none;
  }

  .settings-search {
    align-items: center;
    display: flex;
    gap: 7px;
    margin: 0 2px;
    min-height: 30px;
    padding: 0 8px;
    border: 1px solid var(--line);
    border-radius: 7px;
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
    font: 12px var(--sans);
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

  .settings-search-results {
    animation: settings-search-results-enter var(--ui-duration-base) var(--ui-ease-out);
    display: flex;
    flex-direction: column;
    gap: 12px;
    left: 0;
    max-height: calc(100vh - 190px);
    overflow-y: auto;
    padding: 0 2px 8px;
    position: absolute;
    right: 0;
    top: 40px;
  }

  @keyframes settings-search-results-enter {
    from {
      opacity: 0;
      transform: translate3d(-6px, 0, 0);
    }
    to {
      opacity: 1;
      transform: translate3d(0, 0, 0);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .settings-search-results { animation: none; }
  }

  .settings-search-group {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .settings-search-section {
    color: var(--ink-mute);
    font-size: var(--fs-caption);
    font-weight: 500;
    padding: 2px 8px 4px;
  }

  .settings-search-result {
    width: 100%;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--ink);
    cursor: pointer;
    display: flex;
    flex-direction: column;
    gap: 1px;
    padding: 7px 8px;
    text-align: left;
    transition:
      background-color var(--ui-duration-fast) var(--ui-ease-out),
      color var(--ui-duration-fast) var(--ui-ease-out);
  }

  .settings-search-result:hover { background: var(--control-hover); }

  .settings-search-result:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: -2px;
  }

  .settings-search-result-title {
    font-size: 12px;
    font-weight: 500;
    line-height: 1.3;
  }

  .settings-search-result-hint {
    color: var(--ink-mute);
    font-size: var(--fs-caption);
    line-height: 1.3;
  }

  .rail-pill {
    position: absolute;
    left: 8px;
    right: 8px;
    border-radius: 7px;
    background: var(--control-hover);
    pointer-events: none;
    transition:
      top var(--rail-pill-ms) cubic-bezier(0.33, 1, 0.68, 1),
      height var(--rail-pill-ms) cubic-bezier(0.33, 1, 0.68, 1);
  }

  .rail-pill.rail-pill-snap { transition: none; }

  .rail-pill.rail-pill-hidden { opacity: 0; }
  .rail-pill { opacity: 1; transition: opacity 160ms ease, top var(--rail-pill-ms) cubic-bezier(0.33, 1, 0.68, 1), height var(--rail-pill-ms) cubic-bezier(0.33, 1, 0.68, 1); }

  @media (prefers-reduced-motion: reduce) {
    .settings-rail { --rail-pill-ms: 170ms; }
  }

  .settings-nav-item {
    border: 0;
    background: transparent;
    display: flex;
    align-items: center;
    gap: 9px;
    min-height: 28px;
    padding: 5px 6px;
    border-radius: 7px;
    color: var(--ink-soft);
    cursor: pointer;
    font-size: 12.5px;
    font-weight: 450;
    user-select: none;
    position: relative;
    text-align: left;
    width: 100%;
  }

  .settings-nav-item :global(svg) {
    opacity: 0.75;
    flex-shrink: 0;
    transition: opacity var(--rail-pill-ms) ease, stroke-width var(--rail-pill-ms) ease;
  }

  .settings-rail-windows .settings-nav-item :global(svg) {
    width: 15px;
    height: 15px;
  }

  .settings-nav-item:hover { color: var(--ink-strong); background: var(--control-hover); }

  .settings-nav-item:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: -2px;
  }

  .rail-dot { margin-left: auto; margin-right: 6px; }

  .settings-nav-item.active {
    color: var(--ink);
    font-weight: 500;
  }
  .settings-nav-item.active :global(svg) { opacity: 1; }

  .settings-section-label {
    font-family: var(--sans);
    font-size: var(--fs-caption);
    font-weight: 500;
    color: var(--ink-mute);
    padding: 6px 10px 3px;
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
