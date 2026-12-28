<script lang="ts">
  import Dialog from '../components/Dialog.svelte';
  import Icon from '../components/Icon.svelte';
  import { currentProblems, dictationHealth } from '../dictationHealthStore.svelte';
  import { requestSettingsSearchNavigation, searchSettings, type SettingsSearchEntry } from '../settingsSearch.svelte';
  import type { SettingsSectionId, visibleSettingsSections } from '../settingsSections';
  import { appStore } from '../stores';
  import { invoke } from '../tauri';
  import { transcriptionLanguages } from '../transcriptionLanguages';
  import { haptic } from './native';
  import { phone } from './phone.svelte';
  import { voiceName, voiceSentence, voiceServices } from './voice';

  /** The first page of Settings: what writes your words, then every section with what it is set to. */
  let { groups, section, onopen, onpreload }: {
    groups: ReturnType<typeof visibleSettingsSections>;
    /** The section beside this list, on a screen wide enough for both. */
    section: SettingsSectionId | null;
    onopen: (id: SettingsSectionId) => void;
    onpreload: (id: SettingsSectionId) => void;
  } = $props();

  const problem = $derived(currentProblems()[0] ?? null);
  const input = $derived(dictationHealth.input);

  let mode = $state('manual');
  let values = $state<{ language?: string; history?: string }>({});
  const speech = $derived(voiceServices(input));
  const sentence = $derived(voiceSentence(input, problem, mode));

  const THEMES: Record<string, string> = { system: 'System', dark: 'Dark', light: 'Light', custom: 'Custom', omarchy: 'System' };
  function valueOf(id: SettingsSectionId): string {
    if (id === 'models') return speech[0] ? voiceName(speech[0]) : '';
    if (id === 'general') return transcriptionLanguages.find((item) => item.code === values.language)?.label ?? '';
    if (id === 'text') return appStore.cleanupEnabled ? 'Cleanup on' : 'Cleanup off';
    if (id === 'privacy') return values.history ?? '';
    if (id === 'appearance') return THEMES[appStore.appearanceMode] ?? '';
    if (id === 'about') return appStore.appVersion;
    return '';
  }

  // Read again each time the list comes back into view, because a page may have changed them.
  $effect(() => {
    if (!appStore.settingsOpen || (section !== null && !phone.wide)) return;
    void input;
    void Promise.all([
      invoke<string | null>('get_setting', { key: 'transcription_language' }),
      invoke<string | null>('get_setting', { key: 'history_retention' }),
      invoke<string | null>('get_setting', { key: 'model_selection_mode' }),
    ]).then(([language, history, selection]) => {
      values = { language: language ?? 'en', history: history ?? '30 days' };
      mode = selection ?? 'manual';
    }).catch(() => {});
  });

  let searching = $state(false);
  let query = $state('');
  let field = $state<HTMLInputElement | null>(null);
  const results = $derived(searchSettings(query, groups.flatMap((group) => group.items.map((item) => item.id)), 20));
  export function openSearch(): void { query = ''; searching = true; }
  function pick(entry: SettingsSearchEntry) {
    searching = false;
    onopen(entry.section);
    requestSettingsSearchNavigation(entry);
  }
</script>

<div class="ph-page">
  <header class="ph-head"><h1 class="ph-title">Settings</h1></header>
  {#if sentence}<button type="button" class="ph-say" class:bad={problem?.level === 'blocked'} onclick={() => onopen('models')}>{sentence}</button>{/if}
  <nav aria-label="Settings sections">
    {#each groups as group (group.group)}
      <div class="rows" role="group" aria-label={group.group}>
        {#each group.items as entry (entry.id)}
          {@const value = valueOf(entry.id)}
          <button type="button" class="ph-row" class:current={section === entry.id} aria-current={section === entry.id ? 'page' : undefined}
            aria-labelledby="set-{entry.id}" aria-describedby="set-{entry.id}-now set-{entry.id}-dot"
            onpointerdown={() => onpreload(entry.id)} onclick={() => { haptic('light'); onopen(entry.id); }}>
            <Icon name={entry.icon} size={22} />
            <span class="ph-row-label" id="set-{entry.id}">{entry.label}</span>
            {#if entry.id === 'models' && problem}<span class="ui-dot" class:ui-dot--bad={problem.level === 'blocked'} class:ui-dot--warn={problem.level === 'warning'} id="set-{entry.id}-dot" role="img" aria-label={problem.level === 'blocked' ? 'Dictation is not working' : 'Needs a look'}></span>{/if}
            {#if value && !phone.wide}<span class="ph-row-value" id="set-{entry.id}-now">{value}</span>{/if}
            <Icon name="chevronRight" size={18} />
          </button>
        {/each}
      </div>
    {/each}
  </nav>
</div>

{#if searching}
  <Dialog title="Search settings" class="sheet-tall sheet-field" initialFocus={() => field} onclose={() => (searching = false)}>
    {#if !query.trim()}<p class="ph-empty">Find a setting by name.</p>
    {:else if !results.length}<p class="ph-empty">No settings match "{query.trim()}".</p>{/if}
    {#each results as entry (entry.id)}
      <button type="button" class="ph-row found" onclick={() => pick(entry)}><span class="ph-row-label">{entry.label}<small>{entry.description}</small></span><Icon name="chevronRight" size={18} /></button>
    {/each}
    {#snippet footer()}
      <label class="ph-field">
        <Icon name="search" size={20} />
        <input bind:this={field} bind:value={query} data-autofocus type="text" inputmode="search" enterkeyhint="search" aria-label="Search settings" placeholder="Search settings" autocomplete="off" autocapitalize="off" spellcheck="false"
          onkeydown={(event) => { if (event.key === 'Enter') field?.blur(); }} />
        {#if query}<button type="button" class="ph-clear" aria-label="Clear search" onclick={() => { query = ''; field?.focus(); }}><Icon name="close" size={18} /></button>{/if}
      </label>
    {/snippet}
  </Dialog>
{/if}

<style>
  .rows { padding: 10px 0; }
  .rows + .rows { border-top: 1px solid var(--line); }
  .ph-row.current .ph-row-label { font-weight: 650; }
  .found { align-items: flex-start; }
  .found small { display: block; margin-top: 2px; color: var(--ink-mute); font-size: 14px; font-weight: 400; line-height: 1.4; }
  .found :global(svg) { margin-top: 3px; }
</style>
