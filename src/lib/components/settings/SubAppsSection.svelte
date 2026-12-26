<script lang="ts">
  import { onMount } from 'svelte';
  import { fade } from 'svelte/transition';
  import { invoke } from '../../tauri';
  import { appStore, formatIpcError, type ContextSubApp } from '../../stores';
  import { contextsStore, loadContexts } from '../../contextsStore.svelte';
  import { saveSetting } from '../../settings';
  import { motionMs, MOTION_MS } from '../../motion';
  import EmptyState from '../EmptyState.svelte';
  import SubAppIcon from '../SubAppIcon.svelte';
  import Row from '../Row.svelte';
  import { isMac } from '../../platform';
  import { desktopShortcut, loadDesktopShortcuts } from '../../shortcutStatus.svelte';
  import DesktopShortcutStatus from './DesktopShortcutStatus.svelte';
  import {
    DEFAULT_SUB_APP_CAPTURE_HOTKEY,
    chordFromKeyboardEvent,
    subAppCaptureKeys,
  } from '../../subApps';

  let recording = $state(false);
  let shortcutError = $state('');
  let removingId = $state<number | null>(null);
  let listError = $state('');

  const chord = $derived(appStore.subAppCaptureHotkey || DEFAULT_SUB_APP_CAPTURE_HOTKEY);
  const activeChord = $derived(desktopShortcut('capture')?.active ?? chord);
  const unavailable = $derived(desktopShortcut('capture')?.active === null);
  const keys = $derived(subAppCaptureKeys(activeChord));
  const isDefault = $derived(chord === DEFAULT_SUB_APP_CAPTURE_HOTKEY);
  const subApps = $derived(
    [...contextsStore.subApps].sort((a, b) => a.label.localeCompare(b.label, undefined, { sensitivity: 'base' })),
  );
  const PHRASE = { contains: 'contains', starts_with: 'starts with', equals: 'is' } as const;

  onMount(() => {
    void loadContexts();
    void loadDesktopShortcuts();
  });

  function contextName(subApp: ContextSubApp): string | null {
    if (subApp.context_id === null) return null;
    return contextsStore.contexts.find((context) => context.id === subApp.context_id)?.name ?? null;
  }

  async function saveChord(next: string) {
    const previous = appStore.subAppCaptureHotkey;
    appStore.subAppCaptureHotkey = next;
    shortcutError = '';
    try {
      await saveSetting('sub_app_capture_hotkey', next);
    } catch (err) {
      appStore.subAppCaptureHotkey = previous;
      shortcutError = formatIpcError(err, 'Could not save the sub-app capture shortcut');
    }
  }

  function handleRecordKeydown(event: KeyboardEvent) {
    if (!recording) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.key === 'Escape') {
      recording = false;
      return;
    }
    const next = chordFromKeyboardEvent(event);
    if (!next) return;
    recording = false;
    void saveChord(next);
  }

  async function remove(subApp: ContextSubApp) {
    removingId = subApp.id;
    listError = '';
    try {
      await invoke('delete_sub_app', { id: subApp.id });
      contextsStore.subApps = contextsStore.subApps.filter((item) => item.id !== subApp.id);
    } catch (err) {
      listError = formatIpcError(err, 'Could not remove this sub-app');
    } finally {
      removingId = null;
    }
  }
</script>

<svelte:window onkeydown={handleRecordKeydown} />

<h2 class="settings-h">Sub-apps</h2>
<p class="settings-lede">A sub-app is one window inside an app, such as a Discord server or a code project. It can have its own context group.</p>

<h3 class="settings-subhead first">Shortcut</h3>
<div class="ui-card">
  <Row label="Capture shortcut" description="Focus a window and press this to save it as a sub-app." target="sub-apps-shortcut">
    {#if !isDefault && !recording}<button type="button" class="btn-quiet btn-compact" onclick={() => void saveChord(DEFAULT_SUB_APP_CAPTURE_HOTKEY)}>Reset</button>{/if}
    <button
      type="button"
      class="btn-ghost btn-compact shortcut-btn"
      class:recording
      aria-label={recording ? 'Press the new shortcut, or Escape to cancel' : `Change capture shortcut, currently ${unavailable ? 'unavailable' : keys.join(' + ')}`}
      onclick={() => { recording = !recording; shortcutError = ''; }}
    >
      {#key recording}<span in:fade={{ duration: motionMs(MOTION_MS.fast) }}>{recording ? 'Press keys…' : unavailable ? 'Unavailable' : keys.join(' + ')}</span>{/key}
    </button>
  </Row>
</div>
{#if shortcutError}<p class="section-error" role="alert">{shortcutError}</p>{/if}
<DesktopShortcutStatus id="capture" />
{#if recording}<p class="shortcut-hint">Hold {isMac ? '⌘, ⌥, or ⌃' : 'Ctrl, Alt, or Super'} with a letter, number, or F1 to F12. Escape cancels.</p>{/if}

<h3 class="settings-subhead">Your sub-apps</h3>
<div class="ui-card">
  {#if subApps.length === 0}
    <EmptyState icon="browser" title="No sub-apps yet">
      {#if unavailable}Choose a shortcut that works above.{:else}Focus a window and press {#each keys as key, index}{#if index > 0}{' '}{/if}<kbd>{key}</kbd>{/each}{/if}
    </EmptyState>
  {:else}
    <ul class="sub-app-list">
      {#each subApps as subApp (subApp.id)}
        {@const group = contextName(subApp)}
        {@const app = subApp.app_name ?? subApp.executable}
        <li class="sub-app-row">
          <SubAppIcon {subApp} label={app} size={18} />
          <div class="sub-app-text">
            <div class="sub-app-name" dir="auto">{subApp.label}</div>
            <div class="sub-app-meta">{app} windows whose title {PHRASE[subApp.match_mode]} "{subApp.title_pattern}"</div>
          </div>
          <span class="sub-app-context">{group ? `In ${group}` : 'No group yet'}</span>
          <button type="button" class="btn-quiet btn-compact" onclick={() => void remove(subApp)} disabled={removingId === subApp.id} aria-label={`Remove ${subApp.label}`}>Remove</button>
        </li>
      {/each}
    </ul>
  {/if}
</div>
{#if listError}<p class="section-error" role="alert">{listError}</p>{/if}

<style>
  .shortcut-btn { font-variant-numeric: tabular-nums; }
  .shortcut-btn.recording { border-color: var(--accent); background: var(--accent); color: var(--on-accent); }
  .shortcut-hint, .section-error { margin: var(--s-2) 2px 0; font-size: var(--fs-small); line-height: 1.5; }
  .shortcut-hint { color: var(--ink-mute); }
  .section-error { color: var(--danger); }

  .sub-app-list { margin: 0; padding: 0; list-style: none; container: sub-app-list / inline-size; }
  .sub-app-row { position: relative; display: grid; grid-template-columns: auto minmax(0, 1fr) auto auto; align-items: center; gap: 2px var(--s-3); min-height: 56px; padding: 10px var(--s-2) 10px var(--s-4); }
  .sub-app-row + .sub-app-row::before { position: absolute; inset: 0 0 auto var(--s-4); height: 1px; background: var(--line-soft); content: ''; }
  .sub-app-text { min-width: 0; }
  .sub-app-name { color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; line-height: 1.45; overflow-wrap: anywhere; }
  .sub-app-meta { overflow: hidden; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; text-overflow: ellipsis; white-space: nowrap; }
  .sub-app-context { max-width: 180px; overflow: hidden; color: var(--ink-mute); font-size: var(--fs-small); text-overflow: ellipsis; white-space: nowrap; }
  @container sub-app-list (max-width: 480px) {
    .sub-app-row { grid-template-columns: auto minmax(0, 1fr) auto; }
    .sub-app-context { grid-row: 2; grid-column: 2; }
  }
</style>
