<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Dropdown from '../../components/Dropdown.svelte';
  import Icon from '../../components/Icon.svelte';
  import AppIcon from '../../components/AppIcon.svelte';
  import { appStore } from '../../stores';
  import { formatAppLabel } from './helpers';
  import type { InstalledApp } from '../../appMappings';

  type Props = {
    search: string;
    apps?: string[];
    installedApps?: InstalledApp[];
    appFilter: string | null;
    onSearchChange: (value: string) => void;
    onAppFilterChange: (app: string | null) => void;
  };

  let { search, apps = [], installedApps = [], appFilter, onSearchChange, onAppFilterChange }: Props = $props();

  let open = $state(false);
  let inputEl = $state<HTMLInputElement | null>(null);
  let triggerEl = $state<HTMLButtonElement | null>(null);

  async function selectApp(app: string | null) {
    open = false;
    onAppFilterChange(app);
    await tick();
    triggerEl?.focus();
  }

  onMount(() => {
    const onKeydown = (event: KeyboardEvent) => {
      if (event.key.toLowerCase() !== 'f' || !(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey) return;
      if (appStore.settingsOpen || !inputEl || inputEl.closest('[inert]')) return;
      event.preventDefault();
      inputEl.focus();
      inputEl.select();
    };
    window.addEventListener('keydown', onKeydown);
    return () => window.removeEventListener('keydown', onKeydown);
  });
</script>

<div class="history-toolbar">
  <div class="history-search">
    <Icon name="search" size={14} />
    <input
      bind:this={inputEl}
      class="ui-input"
      type="text"
      placeholder="Search"
      title="Search text, app, or website"
      value={search}
      spellcheck="false"
      autocomplete="off"
      aria-label="Search history"
      oninput={(event) => onSearchChange(event.currentTarget.value)}
      onkeydown={(event) => { if (event.key === 'Escape' && search) { event.stopPropagation(); onSearchChange(''); } }}
    />
    {#if search}
      <button type="button" class="icon-btn clear-btn" aria-label="Clear search" onclick={() => { onSearchChange(''); inputEl?.focus(); }}><Icon name="close" size={12} /></button>
    {/if}
  </div>

  {#if apps.length > 1 || appFilter}
    <Dropdown bind:open closeSelector=".history-app-dropdown">
      <div class="ui-dropdown history-app-dropdown">
        <button
          bind:this={triggerEl}
          type="button"
          class="ui-dropdown-trigger ui-dropdown-trigger--compact"
          aria-haspopup="listbox"
          aria-expanded={open}
          aria-controls="history-app-menu"
          onclick={() => (open = !open)}
        >
          <span class="app-trigger-label">{appFilter ? formatAppLabel(appFilter, installedApps) : 'All apps'}</span>
          <Icon name="chevronDown" size={12} stroke={2} />
        </button>
        {#if open}
          <div id="history-app-menu" class="ui-dropdown-menu ui-dropdown-menu--padded scroll-styled" role="listbox" aria-label="Filter history by app">
            <button type="button" class="ui-dropdown-option" class:active={!appFilter} role="option" aria-selected={!appFilter} onclick={() => selectApp(null)}>All apps</button>
            {#each apps as app}
              <button type="button" class="ui-dropdown-option app-option" class:active={appFilter === app} role="option" aria-selected={appFilter === app} onclick={() => selectApp(app)}>
                <AppIcon exe={app} label={formatAppLabel(app, installedApps)} size={16} />
                <span>{formatAppLabel(app, installedApps)}</span>
              </button>
            {/each}
          </div>
        {/if}
      </div>
    </Dropdown>
  {/if}
</div>

<style>
  .history-toolbar { display: flex; align-items: center; justify-content: flex-end; gap: 8px; flex: 1 1 auto; min-width: 0; }

  .history-search { position: relative; flex: 0 1 220px; min-width: 0; color: var(--ink-faint); }
  .history-search > :global(svg) { position: absolute; top: 50%; left: 10px; transform: translateY(-50%); pointer-events: none; }
  .history-search input { width: 100%; height: 30px; padding: 0 30px; }
  .clear-btn { position: absolute; top: 50%; right: 4px; width: 22px; height: 22px; transform: translateY(-50%); }

  .app-trigger-label { max-width: 160px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  #history-app-menu { width: max-content; min-width: 180px; max-width: 280px; animation: menu-in var(--ui-duration-fast) var(--ui-ease-out); transform-origin: top right; }
  .app-option { display: flex; align-items: center; gap: 9px; }
  .app-option span { overflow: hidden; text-overflow: ellipsis; }
  @keyframes menu-in { from { opacity: 0; transform: translate3d(0, -4px, 0) scale(0.98); } }

  @media (max-width: 720px) {
    .history-search { flex: 1 1 auto; }
    .app-trigger-label { max-width: 88px; }
  }
  @media (prefers-reduced-motion: reduce) {
    #history-app-menu { animation: none; }
  }
</style>
