<script lang="ts">
  import { fade } from 'svelte/transition';
  import Dialog from '../../components/Dialog.svelte';
  import { desktopShortcut } from '../../shortcutStatus.svelte';
  import { appStore } from '../../stores';
  import { emit } from '../../tauri';
  import { subAppCaptureKeys } from '../../subApps';
  import { phone } from '../../phone/phone.svelte';
  import { isAndroid } from '../../platform';
  import { MOTION_MS, motionMs } from '../../motion';
  import TargetPicker, { type TargetPick } from './TargetPicker.svelte';

  let { name, picked, message, count = 0, onpick, onunpick, onclose }: {
    name: string;
    picked: Set<string>;
    /** What the last pick did, such as moving an app out of another group. */
    message: string;
    /** How many things are in the group now. */
    count?: number;
    onpick: (pick: TargetPick) => void;
    onunpick?: (pick: TargetPick) => void;
    onclose: () => void;
  } = $props();

  let input = $state<HTMLInputElement | null>(null);
  const capture = $derived(desktopShortcut('capture'));
  const keys = $derived(subAppCaptureKeys(capture?.active ?? appStore.subAppCaptureHotkey));
</script>

<Dialog title={`Add to ${name}`} width={480} class="add-targets-dialog sheet-tall" description={phone.on ? message || (count === 0 ? 'Nothing yet' : `${count} added`) : ''} initialFocus={() => input} {onclose}>
  <TargetPicker bind:input {picked} {onpick} {onunpick} />
  {#if !phone.on}<div class="status" role="status">{#key message}{#if message}<span in:fade={{ duration: motionMs(MOTION_MS.fast) }}>{message}</span>{/if}{/key}</div>{/if}
  {#if !isAndroid}
    <p class="hint">
      {#if capture?.active !== null}For one window or project of an app, press {#each keys as key, index}{#if index > 0}{' '}{/if}<kbd>{key}</kbd>{/each} in it.{/if}
      <button type="button" class="ui-link" onclick={() => { onclose(); void emit('open-flow:open-settings-section', 'subapps'); }}>{capture?.active === null ? 'Add only one window or project of an app' : 'Manage sub-apps'}</button>
    </p>
  {/if}
  {#snippet footer()}<button type="button" class="btn-primary" onclick={onclose}>Done</button>{/snippet}
</Dialog>

<style>
  .status { min-height: 20px; margin-top: 8px; color: var(--ink-strong); font-size: var(--fs-small); line-height: 20px; overflow-wrap: anywhere; }
  .hint { margin: 4px 0 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.6; text-wrap: pretty; }
  kbd { padding: 1px 5px; border: 1px solid var(--line); border-radius: 4px; background: var(--paper-2); color: var(--ink-soft); font-family: var(--sans); font-size: var(--fs-caption); }
</style>
