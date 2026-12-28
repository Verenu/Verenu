<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { cubicOut } from 'svelte/easing';
  import { flip } from 'svelte/animate';
  import ContextIcon from '../ContextIcon.svelte';
  import Icon from '../Icon.svelte';
  import { invoke } from '../../tauri';
  import { startPolling } from '../../polling';
  import { MEMORY_BASELINE_KEY, MEMORY_SAMPLE_INTERVAL_MS, parseMemoryBaseline, sampleMemoryBaseline } from '../../memoryBaseline';
  import { appStore } from '../../stores';
  import { isAndroid } from '../../platform';
  import { MOTION_MS, motionMs } from '../../motion';
  import { preloadPage } from '../../navigation.svelte';
  import { insightsSession } from '../../views/insights/session.svelte';
  import Brand from './Brand.svelte';
  import SettingsRail from './SettingsRail.svelte';
  import { classifyIpcError } from '../../errors';
  import {
    appLabel,
    contextsStore,
    loadContexts,
    orderedContexts,
    selectContext,
    isPinned,
    EVERYWHERE_ID,
  } from '../../contextsStore.svelte';
  import type { Context } from '../../stores';
  import {
    getActiveDownloads,
    downloadUi,
    cancelDownload,
    acknowledgeDownloads,
  } from '../../downloadManager.svelte';

  /** Smaller changes than this are noise, and redrawing for them keeps an idle window busy. */
  const MEMORY_STEP_MB = 5;
  let memoryMb = $state(0);
  let memoryBaseline = $state.raw(parseMemoryBaseline(null));
  const memoryTitle = $derived(
    `Verenu is using about ${memoryMb} MB of memory.` +
      (memoryBaseline.samples > 0 ? ` Your average is ${Math.round(memoryBaseline.averageMb)} MB.` : ''),
  );

  onMount(() => {
    let active = true;
    let lastSampleAt = -Infinity;
    try { memoryBaseline = parseMemoryBaseline(localStorage.getItem(MEMORY_BASELINE_KEY)); } catch {}
    const refresh = async () => {
      try {
        const next = await invoke<number>('get_memory_mb');
        if (!active || !Number.isFinite(next) || next <= 0) return;
        const now = performance.now();
        if (now - lastSampleAt >= MEMORY_SAMPLE_INTERVAL_MS) {
          const updated = sampleMemoryBaseline(memoryBaseline, next);
          lastSampleAt = now;
          if (updated !== memoryBaseline) {
            memoryBaseline = updated;
            try { localStorage.setItem(MEMORY_BASELINE_KEY, JSON.stringify(updated)); } catch {}
          }
        }
        if (Math.abs(next - memoryMb) >= MEMORY_STEP_MB) memoryMb = Math.round(next);
      } catch {}
    };
    const poll = startPolling(refresh, MEMORY_SAMPLE_INTERVAL_MS);
    return () => { active = false; poll.stop(); };
  });

  const HOME_NAV_ITEMS = [
    { id: 'home', label: 'Home', icon: 'home' },
    { id: 'insights', label: 'Insights', icon: 'chart' },
  ] as const;
  const STYLE_NAV_ITEMS = [{ id: 'style', label: 'Style', icon: 'pencil' }] as const;
  const LEGACY_NAV_ITEMS = [
    { id: 'dictionary', label: 'Dictionary', icon: 'book' },
    { id: 'snippets', label: 'Snippets', icon: 'scissors' },
  ] as const;

  const navItems = $derived(
    appStore.legacyFeaturesEnabled
      ? [...HOME_NAV_ITEMS, ...LEGACY_NAV_ITEMS, ...STYLE_NAV_ITEMS]
      : [...HOME_NAV_ITEMS, ...STYLE_NAV_ITEMS]
  );

  const activeDownloads = $derived(getActiveDownloads());
  const doneDownloads = $derived.by(() => {
    const activeKeys = new Set(activeDownloads.map((item) => item.key));
    return downloadUi.completed.filter((entry) => !activeKeys.has(entry.key));
  });
  const showDownloadPanel = $derived(activeDownloads.length > 0 || doneDownloads.length > 0);

  let prevSettingsOpen = appStore.settingsOpen;
  $effect(() => {
    const open = appStore.settingsOpen;
    if (prevSettingsOpen && !open) acknowledgeDownloads();
    prevSettingsOpen = open;
  });

  const showContexts = $derived(!appStore.legacyFeaturesEnabled);
  const contextRows = $derived(orderedContexts(contextsStore.contexts));

  /** Below this many groups, reading the list is faster than typing. */
  const FILTER_FROM = 12;
  let filter = $state('');
  const showFilter = $derived(contextRows.length >= FILTER_FROM);
  const query = $derived(showFilter ? filter.trim().toLowerCase() : '');
  const visibleRows = $derived(query ? contextRows.filter((context) => context.name.toLowerCase().includes(query)) : contextRows);
  const lastPinnedId = $derived(visibleRows.filter(isPinned).pop()?.id);

  onMount(() => { void loadContexts(); });

  /** Without an icon of its own, a group is told apart by its first letters in the narrow rail. */
  function initials(name: string): string {
    const words = name.trim().split(/\s+/);
    return words.slice(0, 2).map((word) => [...word][0] ?? '').join('').toUpperCase() || '?';
  }

  function rowTitle(context: Context): string {
    if (context.is_everywhere) return `${context.name}\nUsed when no other group matches`;
    const targets = [
      ...contextsStore.targets.filter((target) => target.context_id === context.id).map((target) => appLabel(target.executable, target.app_name)),
      ...contextsStore.websites.filter((site) => site.context_id === context.id).map((site) => site.domain),
    ];
    const extra = targets.length > 6 ? `, and ${targets.length - 6} more` : '';
    return targets.length ? `${context.name}\n${targets.slice(0, 6).join(', ')}${extra}` : context.name;
  }

  function openContext(id: number) {
    selectContext(id);
    appStore.currentPage = 'contexts';
    closeContextMenu();
  }

  function createContext() {
    contextsStore.modalRequest = { mode: 'create' };
    appStore.currentPage = 'contexts';
    closeContextMenu();
  }

  /** The list is one Tab stop: the open group, or wherever the arrow keys last were. */
  let lastFocusedId = $state<number | null>(null);
  const tabStopId = $derived.by(() => {
    const openId = appStore.currentPage === 'contexts' ? contextsStore.selectedId : null;
    const has = (id: number | null) => visibleRows.some((context) => context.id === id);
    return has(lastFocusedId) ? lastFocusedId : has(openId) ? openId : visibleRows[0]?.id;
  });

  function handleRowKeydown(id: number, event: KeyboardEvent & { currentTarget: HTMLElement }) {
    const row = event.currentTarget;
    if (event.key === 'ContextMenu' || (event.key === 'F10' && event.shiftKey)) {
      event.preventDefault();
      const rect = row.getBoundingClientRect();
      openContextMenu(id, row, rect.bottom, rect.left + 24, false, true);
      return;
    }
    if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
    const rows = [...(row.closest('.ctx-list')?.querySelectorAll<HTMLElement>('.ctx-row') ?? [])];
    const at = rows.indexOf(row);
    const next =
      event.key === 'ArrowDown' ? Math.min(at + 1, rows.length - 1)
      : event.key === 'ArrowUp' ? Math.max(at - 1, 0)
      : event.key === 'Home' ? 0
      : event.key === 'End' ? rows.length - 1
      : -1;
    if (next < 0) return;
    event.preventDefault();
    rows[next].focus();
  }

  let contextMenu = $state<{ id: number; top: number; left: number; alignRight: boolean } | null>(null);
  let contextMenuEl = $state<HTMLElement | null>(null);
  let menuTrigger: HTMLElement | null = null;
  let contextDeleteArmed = $state(false);
  let contextError = $state('');
  const MENU_VIEWPORT_MARGIN = 8;

  const menuContext = $derived(
    contextMenu ? contextsStore.contexts.find((c) => c.id === contextMenu!.id) ?? null : null
  );

  function closeContextMenu(returnFocus = false) {
    if (returnFocus) menuTrigger?.focus();
    contextMenu = null;
    contextDeleteArmed = false;
  }

  function openContextMenu(id: number, trigger: HTMLElement | null, top: number, left: number, alignRight: boolean, focusFirst = false) {
    if (contextMenu?.id === id) {
      closeContextMenu();
      return;
    }
    menuTrigger = trigger;
    contextMenu = { id, top, left, alignRight };
    contextDeleteArmed = false;
    void tick().then(() => {
      (focusFirst ? contextMenuEl?.querySelector<HTMLElement>('[role="menuitem"]') : contextMenuEl)?.focus({ preventScroll: true });
    });
  }

  function toggleContextMenuFromKebab(id: number, event: MouseEvent & { currentTarget: HTMLElement }) {
    const rect = event.currentTarget.getBoundingClientRect();
    openContextMenu(id, event.currentTarget, rect.bottom + 4, rect.right, true, event.detail === 0);
  }

  function handleContextRowContextMenu(id: number, event: MouseEvent & { currentTarget: HTMLElement }) {
    event.preventDefault();
    contextMenu = null;
    const row = event.currentTarget.querySelector<HTMLElement>('.ctx-row');
    // The keyboard's menu key reports no pointer position.
    const rect = event.currentTarget.getBoundingClientRect();
    const fromKeyboard = event.button !== 2;
    openContextMenu(id, row, fromKeyboard ? rect.bottom : event.clientY + 4, fromKeyboard ? rect.left + 24 : event.clientX, false, fromKeyboard);
  }

  function handleMenuKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      closeContextMenu(true);
      return;
    }
    if (event.key === 'Tab') { closeContextMenu(true); return; }
    const items = [...(contextMenuEl?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])];
    const at = items.indexOf(document.activeElement as HTMLElement);
    const next =
      event.key === 'ArrowDown' ? (at + 1) % items.length
      : event.key === 'ArrowUp' ? (at <= 0 ? items.length : at) - 1
      : event.key === 'Home' ? 0
      : event.key === 'End' ? items.length - 1
      : -1;
    if (next < 0) return;
    event.preventDefault();
    items[next]?.focus();
  }

  $effect(() => {
    const el = contextMenuEl;
    const menu = contextMenu;
    if (!el || !menu) return;
    const width = el.offsetWidth;
    const height = el.offsetHeight;
    const desiredLeft = menu.alignRight ? menu.left - width : menu.left;
    const left = Math.max(
      MENU_VIEWPORT_MARGIN,
      Math.min(desiredLeft, window.innerWidth - width - MENU_VIEWPORT_MARGIN),
    );
    const top = Math.max(
      MENU_VIEWPORT_MARGIN,
      Math.min(menu.top, window.innerHeight - height - MENU_VIEWPORT_MARGIN),
    );
    if (left === menu.left && top === menu.top && !menu.alignRight) return;
    contextMenu = { ...menu, left, top, alignRight: false };
  });

  $effect(() => {
    if (!contextMenu) return;
    const handleClose = (event: Event) => {
      if (event.target instanceof Element && event.target.closest('.ctx-kebab, .ctx-menu')) return;
      closeContextMenu();
    };
    const timeout = window.setTimeout(() => {
      window.addEventListener('pointerdown', handleClose);
      window.addEventListener('scroll', handleClose, { capture: true, passive: true });
    });
    return () => {
      window.clearTimeout(timeout);
      window.removeEventListener('pointerdown', handleClose);
      window.removeEventListener('scroll', handleClose, { capture: true });
    };
  });

  function editContext(context: Context) {
    contextsStore.selectedId = context.id;
    contextsStore.modalRequest = { mode: 'edit', id: context.id };
    appStore.currentPage = 'contexts';
    closeContextMenu();
  }

  function editContextById(id: number) {
    const context = contextsStore.contexts.find((candidate) => candidate.id === id);
    if (context) editContext(context);
  }

  function duplicateContextName(sourceName: string) {
    const names = new Set(contextsStore.contexts.map((context) => context.name.toLowerCase()));
    for (let copyNumber = 1; copyNumber < 10_000; copyNumber += 1) {
      const suffix = copyNumber === 1 ? ' copy' : ` copy ${copyNumber}`;
      const baseLength = Math.max(1, 30 - [...suffix].length);
      const base = [...sourceName].slice(0, baseLength).join('').trimEnd() || 'Context';
      const candidate = `${base}${suffix}`;
      if (!names.has(candidate.toLowerCase())) return candidate;
    }
    throw new Error('Could not find an available name for the duplicated context');
  }

  async function duplicateContext(context: Context) {
    if (context.is_everywhere) return;
    closeContextMenu();
    try {
      const [dictionary, snippets] = await Promise.all([
        invoke<{ id: number; assigned_to_context?: boolean }[]>('get_context_dictionary', { contextId: context.id }),
        invoke<{ id: number; assigned_to_context?: boolean }[]>('get_context_snippets', { contextId: context.id }),
      ]);
      const duplicate = await invoke<Context>('create_context', {
        name: duplicateContextName(context.name),
        icon: context.icon,
        tone: context.tone,
        cleanupIntensity: context.cleanup_intensity,
        customInstructions: context.custom_instructions,
        contextualFormattingOverride: context.contextual_formatting_override,
      });
      try {
        if (context.color) {
          await invoke('update_context_color', { contextId: duplicate.id, color: context.color });
          duplicate.color = context.color;
        }
        await Promise.all([
          ...dictionary.filter((entry) => entry.assigned_to_context !== false).map((entry) => invoke('set_dictionary_context_assignment', {
            contextId: duplicate.id,
            dictionaryId: entry.id,
            assigned: true,
          })),
          ...snippets.filter((snippet) => snippet.assigned_to_context !== false).map((snippet) => invoke('set_snippet_context_assignment', {
            contextId: duplicate.id,
            snippetId: snippet.id,
            assigned: true,
          })),
        ]);
      } catch (error) {
        await invoke('delete_context', { contextId: duplicate.id }).catch(() => undefined);
        throw error;
      }
      contextsStore.contexts = [...contextsStore.contexts, duplicate];
      selectContext(duplicate.id);
      appStore.currentPage = 'contexts';
    } catch (error) {
      contextError = classifyIpcError(error).message;
    }
  }

  async function togglePin(context: Context) {
    const pinned = !context.pinned_at;
    closeContextMenu();
    try {
      await invoke('set_context_pinned', { contextId: context.id, pinned });
      const contexts = await invoke<Context[]>('get_contexts');
      contextsStore.contexts = contexts ?? [];
    } catch (error) {
      contextError = classifyIpcError(error).message;
    }
  }

  async function deleteContext(context: Context) {
    if (context.is_everywhere) return;
    if (!contextDeleteArmed) {
      contextDeleteArmed = true;
      return;
    }
    try {
      await invoke('delete_context', { contextId: context.id });
      contextsStore.contexts = contextsStore.contexts.filter((c) => c.id !== context.id);
      contextsStore.targets = contextsStore.targets.filter((t) => t.context_id !== context.id);
      contextsStore.websites = contextsStore.websites.filter((w) => w.context_id !== context.id);
      if (contextsStore.selectedId === context.id) contextsStore.selectedId = EVERYWHERE_ID;
      window.dispatchEvent(new Event('verenu:context-saved'));
    } catch (error) {
      contextError = classifyIpcError(error).message;
    } finally {
      closeContextMenu();
    }
  }
</script>

<aside class="sidebar" class:rail-settings={appStore.settingsOpen}>
  <Brand />

  <div class="nav-section">
    {#if appStore.settingsOpen}
      <div class="rail-view rail-view-settings"><SettingsRail /></div>
    {:else}
      <nav class="rail-view rail-view-app rail-list-app" aria-label="Pages">
        {#each navItems as entry (entry.id)}
          {@const active = appStore.currentPage === entry.id}
          <button
            type="button"
            class="nav-item"
            class:active
            aria-current={active ? 'page' : undefined}
            title={entry.label}
            data-debug-id={`nav.${entry.id}`}
            onpointerenter={() => preloadPage(entry.id)}
            onfocus={() => preloadPage(entry.id)}
            onclick={() => { if (entry.id === 'insights') insightsSession.tab = null; appStore.currentPage = entry.id; }}
          >
            <Icon name={entry.icon} />
            <span>{entry.label}</span>
          </button>
        {/each}
      </nav>
    {/if}
  </div>

  {#if showContexts}
    <div class="ctx-section" class:ctx-section-hidden={appStore.settingsOpen} inert={appStore.settingsOpen}>
      <div class="ctx-head">
        <span class="ctx-head-label">Context groups</span>
        <button type="button" class="icon-btn ctx-add" aria-label="New context group" title="New context group" onpointerenter={() => preloadPage('contexts')} onclick={createContext}>
          <Icon name="plus" size={14} stroke={2} />
        </button>
      </div>

      {#if showFilter}
        <label class="ctx-filter">
          <Icon name="search" size={13} />
          <input
            type="text"
            placeholder="Filter"
            aria-label="Filter context groups"
            spellcheck="false"
            autocomplete="off"
            bind:value={filter}
            onkeydown={(event) => { if (event.key === 'Escape' && filter) { event.stopPropagation(); filter = ''; } }}
          />
          {#if filter}
            <button type="button" aria-label="Clear filter" onclick={() => { filter = ''; }}><Icon name="close" size={12} /></button>
          {/if}
        </label>
      {/if}

      {#if contextError}
        <p class="ctx-error" role="alert">{contextError}</p>
      {/if}

      <span class="sr-only" id="ctx-keys">Arrow keys move between groups. Shift+F10 opens more actions.</span>
      <div class="ctx-list" role="group" aria-label="Context groups">
        {#each visibleRows as context (context.id)}
          {@const active = appStore.currentPage === 'contexts' && contextsStore.selectedId === context.id}
          <div
            class="ctx-row-wrap"
            class:last-pinned={context.id === lastPinnedId}
            class:menu-open={contextMenu?.id === context.id}
            oncontextmenu={(event) => handleContextRowContextMenu(context.id, event)}
            role="presentation"
            animate:flip={{ duration: query ? 0 : motionMs(MOTION_MS.base), easing: cubicOut }}
          >
            <button
              type="button"
              class="ctx-row"
              class:active
              aria-current={active ? 'page' : undefined}
              title={rowTitle(context)}
              data-debug-id={`context.${context.id}`}
              onpointerenter={() => preloadPage('contexts')}
              tabindex={context.id === tabStopId ? 0 : -1}
              aria-describedby="ctx-keys"
              onfocus={() => { lastFocusedId = context.id; preloadPage('contexts'); }}
              onkeydown={(event) => handleRowKeydown(context.id, event)}
              onclick={() => openContext(context.id)}
            >
              <span class="ctx-icon" class:ctx-icon-plain={!context.icon && !context.is_everywhere} style:color={context.color || null} aria-hidden="true">
                {#if context.is_everywhere}<Icon name="globe" />{:else}<ContextIcon icon={context.icon} size={16} />{/if}
              </span>
              {#if !context.icon && !context.is_everywhere}<span class="ctx-initials" style:color={context.color || null} aria-hidden="true">{initials(context.name)}</span>{/if}
              <span class="ctx-name">{context.name}</span>
              {#if isPinned(context)}<span class="ctx-pin"><Icon name="pin" size={12} /><span class="sr-only">Pinned</span></span>{/if}
            </button>
            <button
              type="button"
              class="icon-btn ctx-kebab"
              tabindex="-1"
              title="More actions (Shift+F10)"
              aria-label={`More actions for ${context.name}`}
              aria-haspopup="menu"
              aria-expanded={contextMenu?.id === context.id}
              onclick={(event) => toggleContextMenuFromKebab(context.id, event)}
            >
              <Icon name="more" size={15} />
            </button>
          </div>
        {:else}
          {#if query}<p class="ctx-none" role="status">No group matches</p>{/if}
        {/each}
      </div>
    </div>
  {:else}
    <div class="sidebar-spacer"></div>
  {/if}

  {#if showDownloadPanel}
    <div class="dl-panel">
      {#each activeDownloads as item (item.key)}
        {@const percent = Math.round(Math.max(0, Math.min(100, item.percent)))}
        <div class="dl-item" title={`${item.label} ${item.name}`}>
          <div class="dl-line">
            <span class="dl-name">{item.name}</span>
            <span class="dl-value ui-num">{item.indeterminate ? item.label : `${percent}%`}</span>
            <button type="button" class="icon-btn dl-cancel" aria-label={`Cancel ${item.name} download`} title="Cancel download" onclick={() => cancelDownload(item)}>
              <Icon name="close" size={12} />
            </button>
          </div>
          {#if !item.indeterminate}
            <div class="dl-track" role="progressbar" aria-label={`${item.label} ${item.name}`} aria-valuenow={percent} aria-valuemin={0} aria-valuemax={100}>
              <span style:transform={`scaleX(${percent / 100})`}></span>
            </div>
          {/if}
        </div>
      {/each}
      {#each doneDownloads as entry (entry.key)}
        <div class="dl-line dl-done" title={`${entry.name} is ready`}>
          <Icon name="check" size={14} stroke={2} />
          <span class="dl-name">{entry.name} ready</span>
        </div>
      {/each}
    </div>
  {/if}

  <div class="sidebar-foot">
    <button
      type="button"
      class={appStore.settingsOpen ? 'settings-back' : 'nav-item'}
      title={appStore.settingsOpen ? 'Back to app' : 'Settings'}
      data-debug-id={appStore.settingsOpen ? 'nav.back' : 'nav.settings'}
      onclick={() => { appStore.settingsOpen = !appStore.settingsOpen; }}
    >
      <Icon name={appStore.settingsOpen ? 'chevronLeft' : 'settings'} />
      <span>{appStore.settingsOpen ? 'Back to app' : 'Settings'}</span>
    </button>
    {#if !appStore.isOnline || (memoryMb > 0 && !isAndroid)}
      <div class="side-status">
        {#if !appStore.isOnline}
          <span class="side-offline" title="No internet connection"><Icon name="wifiOff" size={14} /><span>Offline</span></span>
        {/if}
        {#if memoryMb > 0 && !isAndroid}
          <span class="side-memory ui-num" title={memoryTitle}>{appStore.isOnline ? 'Memory ' : ''}{memoryMb} MB</span>
        {/if}
      </div>
    {/if}
  </div>
</aside>

{#if contextMenu && menuContext}
  <div
    class="ui-dropdown-menu ui-dropdown-menu--padded ctx-menu"
    role="menu"
    aria-label={`Actions for ${menuContext.name}`}
    tabindex="-1"
    bind:this={contextMenuEl}
    style="top: {contextMenu.top}px; left: {contextMenu.left}px;"
    onpointerdown={(event) => event.stopPropagation()}
    onkeydown={handleMenuKeydown}
    oncontextmenu={(event) => event.preventDefault()}
  >
    <button class="ui-dropdown-option" type="button" role="menuitem" onclick={() => editContextById(menuContext.id)}>Edit</button>
    {#if !menuContext.is_everywhere}
      <button class="ui-dropdown-option" type="button" role="menuitem" onclick={() => void duplicateContext(menuContext)}>Duplicate</button>
    {/if}
    <button class="ui-dropdown-option" type="button" role="menuitem" onclick={() => void togglePin(menuContext)}>
      {menuContext.pinned_at ? 'Unpin' : 'Pin'}
    </button>
    {#if !menuContext.is_everywhere}
      <button
        class="ui-dropdown-option ctx-menu-delete"
        class:is-armed={contextDeleteArmed}
        type="button"
        role="menuitem"
        onclick={() => void deleteContext(menuContext)}
      >
        {contextDeleteArmed ? 'Confirm delete' : 'Delete'}
      </button>
    {/if}
  </div>
{/if}

<style>
  .sidebar {
    --side-pad: 8px;
    --side-row: 32px;
    width: var(--sidebar-w);
    background: var(--sidebar-bg);
    border-right: 1px solid var(--line);
    margin-bottom: calc(-1 * var(--app-gutter));
    position: relative;
    z-index: 61;
    display: flex;
    flex-direction: column;
    flex-shrink: 0;
    overflow: hidden;
    user-select: none;
  }

  :global(.app[data-android='true']) .sidebar { padding-bottom: calc(var(--safe-bottom) + 12px); }

  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  /* Swapping the rail replaces it at once. The new one fades in where it stays, so a target never moves. */
  .rail-view,
  .ctx-section:not(.ctx-section-hidden) { animation: rail-settle var(--ui-duration-base) var(--ui-ease-out); }

  @keyframes rail-settle { from { opacity: 0.001; } }

  .rail-settings .nav-section {
    flex: 1;
    min-height: 0;
    overflow-x: hidden;
    overflow-y: auto;
    scrollbar-width: none;
  }

  .rail-view-app {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 14px var(--side-pad) 0;
  }

  .nav-item,
  .settings-back,
  .ctx-row {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    height: var(--side-row);
    padding: 0 10px;
    border: 0;
    border-radius: var(--r-sm);
    background: transparent;
    color: var(--ink-soft);
    font-size: 13px;
    font-weight: 450;
    line-height: 20px;
    text-align: left;
    transition: background-color var(--ui-duration-press) var(--ui-ease-out);
  }
  .nav-item :global(svg),
  .settings-back :global(svg) { color: var(--ink-mute); }

  .nav-item:hover,
  .settings-back:hover,
  .ctx-row-wrap:hover .ctx-row,
  .menu-open .ctx-row { background: var(--control-hover); color: var(--ink-strong); }

  .nav-item.active,
  .ctx-row-wrap .ctx-row.active { background: var(--control-active); color: var(--ink); font-weight: 550; }
  .nav-item.active :global(svg) { color: var(--ink); }

  .nav-item:focus-visible,
  .settings-back:focus-visible,
  .ctx-row:focus-visible,
  .ctx-kebab:focus-visible,
  .ctx-add:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; box-shadow: none; }

  .sidebar-spacer { flex: 1; }
  .rail-settings .sidebar-spacer { display: none; }

  .ctx-section {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    padding-top: 18px;
  }

  /* Out of the way but still laid out, so the list keeps its scroll position. */
  .ctx-section-hidden {
    position: absolute;
    inset: 0;
    visibility: hidden;
    pointer-events: none;
  }

  .ctx-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 28px;
    margin: 0 calc(var(--side-pad) + 4px) 2px calc(var(--side-pad) + 10px);
  }

  .ctx-head-label {
    color: var(--ink-mute);
    font-size: var(--fs-small);
    font-weight: 500;
  }

  .ctx-add { width: 24px; height: 24px; }

  .ctx-filter {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 30px;
    margin: 0 var(--side-pad) 6px;
    padding: 0 10px;
    border: 1px solid var(--line);
    border-radius: var(--r-sm);
    color: var(--ink-faint);
    cursor: text;
  }
  .ctx-filter:focus-within { border-color: color-mix(in srgb, var(--accent) 60%, var(--line-strong)); box-shadow: var(--ui-focus-ring); }
  .ctx-filter input {
    flex: 1;
    min-width: 0;
    padding: 0;
    border: 0;
    outline: 0;
    background: transparent;
    color: var(--ink);
    font: 13px var(--sans);
  }
  .ctx-filter input::placeholder { color: var(--ink-faint); }
  .ctx-filter button {
    display: grid;
    place-items: center;
    width: 20px;
    height: 20px;
    margin-right: -6px;
    padding: 0;
    border: 0;
    border-radius: var(--r-xs);
    background: transparent;
    color: var(--ink-mute);
  }
  .ctx-filter button:hover { background: var(--control-hover); color: var(--ink); }

  .ctx-error,
  .ctx-none {
    margin: 4px calc(var(--side-pad) + 10px) 8px;
    font-size: var(--fs-small);
    line-height: 1.4;
  }
  .ctx-error { color: var(--danger); }
  .ctx-none { color: var(--ink-mute); }

  .ctx-list {
    flex: 1;
    min-height: 0;
    overflow-x: hidden;
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: 0 var(--side-pad) 8px;
    scrollbar-width: thin;
    scrollbar-color: transparent transparent;
  }
  .ctx-list:hover,
  .ctx-list:focus-within { scrollbar-color: var(--line-strong) transparent; }

  .ctx-row-wrap { position: relative; }
  .ctx-row-wrap + .ctx-row-wrap { margin-top: 1px; }
  .ctx-row-wrap.last-pinned:not(:last-child) { margin-bottom: 10px; }

  .ctx-icon {
    display: grid;
    place-items: center;
    flex: 0 0 16px;
    height: 16px;
    color: var(--ink-mute);
  }
  .ctx-initials { display: none; }

  .ctx-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* The pin and the menu button share one place, so nothing shifts on hover. Until then the name gets the room. */
  .ctx-row { padding-right: 8px; }
  .ctx-pin { display: grid; place-items: center; flex: 0 0 16px; color: var(--ink-faint); }
  .ctx-row-wrap:hover .ctx-row,
  .ctx-row-wrap:has(:focus-visible) .ctx-row,
  .menu-open .ctx-row { padding-right: 34px; }
  .ctx-row-wrap:hover .ctx-pin,
  .ctx-row-wrap:has(:focus-visible) .ctx-pin,
  .menu-open .ctx-pin { display: none; }

  .ctx-kebab {
    position: absolute;
    top: 4px;
    right: 4px;
    width: 24px;
    height: 24px;
    opacity: 0;
  }
  .ctx-row-wrap:hover .ctx-kebab,
  .ctx-row-wrap:has(:focus-visible) .ctx-kebab,
  .menu-open .ctx-kebab { opacity: 1; }

  @media (hover: none) {
    .ctx-kebab { opacity: 1; }
    .ctx-row { padding-right: 34px; }
    .ctx-pin { display: none; }
  }

  .ctx-menu {
    position: fixed;
    right: auto;
    z-index: 70;
    min-width: 148px;
    outline: 0;
    transform-origin: top;
    animation: menu-in var(--ui-duration-fast) var(--ui-ease-out);
  }
  @keyframes menu-in { from { opacity: 0; transform: translate3d(0, -4px, 0) scale(0.98); } }
  .ctx-menu .ctx-menu-delete:hover { color: var(--danger); }
  .ctx-menu .ctx-menu-delete.is-armed,
  .ctx-menu .ctx-menu-delete.is-armed:hover { color: var(--danger); font-weight: 500; background: var(--danger-bg); }

  .dl-panel {
    display: flex;
    flex-direction: column;
    gap: 10px;
    flex-shrink: 0;
    max-height: min(30vh, 200px);
    overflow-y: auto;
    padding: 10px calc(var(--side-pad) + 10px);
    border-top: 1px solid var(--line);
  }
  .dl-line {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 20px;
    color: var(--ink-soft);
    font-size: var(--fs-small);
  }
  .dl-name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .dl-value { color: var(--ink-mute); font-size: var(--fs-caption); }
  .dl-cancel { width: 20px; height: 20px; margin-right: -4px; }
  .dl-done :global(svg) { color: var(--success); }
  .dl-track { height: 3px; margin-top: 5px; overflow: hidden; border-radius: 999px; background: var(--control-active); }
  .dl-track span { display: block; height: 100%; background: var(--voice); transform-origin: left; transition: transform var(--ui-duration-base) linear; }

  .sidebar-foot {
    flex-shrink: 0;
    padding: 8px var(--side-pad) 10px;
    border-top: 1px solid var(--line);
  }

  .side-status {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 10px 0;
    color: var(--ink-mute);
    font-size: var(--fs-caption);
    line-height: 16px;
  }
  .side-offline { display: inline-flex; align-items: center; gap: 6px; color: var(--ink-soft); font-weight: 500; }

  @media (max-width: 720px) {
    .sidebar { width: 58px; }
    .sidebar :global(.brand) { padding-inline: 0; justify-content: center; }
    .sidebar :global(.brand-name) { display: none; }
    .nav-item,
    .settings-back,
    .sidebar .ctx-row-wrap .ctx-row { justify-content: center; padding-inline: 0; }
    .nav-item > span,
    .settings-back > span,
    .ctx-head-label,
    .ctx-filter,
    .ctx-name,
    .ctx-pin,
    .ctx-kebab,
    .ctx-icon-plain,
    .side-memory,
    .side-offline > span,
    .dl-name,
    .dl-cancel { display: none; }
    .ctx-head { justify-content: center; margin-inline: 0; }
    .ctx-initials {
      display: block;
      color: var(--ink-mute);
      font-size: var(--fs-caption);
      font-weight: 600;
      letter-spacing: 0.02em;
    }
    .active .ctx-initials { color: var(--ink); }
    .dl-panel { padding-inline: var(--side-pad); }
    .dl-line { justify-content: center; }
    .side-status { justify-content: center; padding-inline: 0; }
  }

  @media (prefers-reduced-motion: reduce) {
    .ctx-menu { animation-name: rail-settle; }
    .dl-track span { transition: none; }
  }
</style>
