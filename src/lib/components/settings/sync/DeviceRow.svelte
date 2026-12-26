<script lang="ts">
  import { slide } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import Disclosure from '../../Disclosure.svelte';
  import Icon from '../../Icon.svelte';
  import IntegrationMenu from '../IntegrationMenu.svelte';
  import { icons } from '../../../icons';
  import { MOTION_MS, motionMs } from '../../../motion';
  import type { PairedDevice } from '../../../syncStore.svelte';
  import ConnectionEditor from './ConnectionEditor.svelte';
  import { describeDevice, deviceIcon, relativeTime, type NextStep } from './deviceState';

  let { device, now, syncing, blocked, removing, editing, returnDetails, thisName, onsync, onstep, onedit, onremove, onsaved, ondone, oncopy }: {
    device: PairedDevice;
    now: number;
    /** This row asked for a sync. */
    syncing: boolean;
    /** Another row's sync is starting. */
    blocked: boolean;
    removing: boolean;
    editing: boolean;
    /** Set right after pairing by address, when the other device still needs this one's details. */
    returnDetails: boolean;
    thisName: string;
    onsync: () => void;
    onstep: (step: NextStep) => void;
    onedit: (open: boolean) => void;
    onremove: () => void;
    onsaved: () => void;
    ondone: () => void;
    oncopy: () => Promise<boolean>;
  } = $props();

  const view = $derived(describeDevice(device, now));
  const working = $derived(syncing || device.state === 'syncing');
  const route = $derived(device.connection_address ? 'through Tailscale' : device.online ? 'on this network' : '');
  const time = $derived(device.last_sync_at ? `Last synced ${relativeTime(device.last_sync_at, now)}${route ? `, ${route}` : ''}` : route ? `Never synced, ${route}` : 'Never synced');
  const menuId = $derived(`sync-menu-${device.uuid}`);
  const slideParams = () => ({ duration: motionMs(MOTION_MS.base), easing: cubicOut });
  let copied = $state(false);

  function closeEditor() {
    onedit(false);
    requestAnimationFrame(() => document.getElementById(menuId)?.focus());
  }
</script>

<div class="device" data-tone={view.tone}>
  <div class="device-row">
    <span class="device-icon"><Icon name={deviceIcon(device.name)} size={20} /></span>
    <div class="device-main">
      <div class="device-name">{device.name}</div>
      <div class="device-state">
        <span class="state"><i class="ui-dot" class:ui-dot--ok={view.tone === 'ok'} class:ui-dot--warn={view.tone === 'warn'} class:ui-dot--bad={view.tone === 'bad'} class:ui-dot--voice={view.tone === 'busy'} aria-hidden="true"></i>{view.label}</span>
        <span class="time">{time}</span>
      </div>
    </div>
    <div class="device-actions">
      {#if view.problem?.step !== 'retry'}
        <button type="button" class="icon-btn" title="Sync now" aria-label="Sync {device.name} now" onclick={onsync} disabled={working || blocked}>
          <span class="sync-glyph" class:spin={working}><Icon name="refresh" size={16} /></span>
        </button>
      {/if}
      <IntegrationMenu
        label="More for {device.name}"
        triggerId={menuId}
        items={[
          { label: device.connection_address ? 'Change address' : 'Add an address', icon: icons.link, onselect: () => onedit(true) },
          { label: 'Remove device', icon: icons.trash, danger: true, disabled: removing, onselect: onremove },
        ]}
      />
    </div>
  </div>

  {#if view.problem}
    <div class="problem" transition:slide={slideParams()}>
      <p>{view.problem.cause}{view.problem.next ? ` ${view.problem.next}` : ''}</p>
      <div class="problem-actions">
        <button type="button" class="btn-ghost btn-compact" disabled={working || blocked || removing} onclick={() => onstep(view.problem!.step)}>
          {working && view.problem.step === 'retry' ? 'Trying…' : view.problem.stepLabel}
        </button>
        {#if view.raw}
          <Disclosure label="Technical detail" id="sync-error-{device.uuid}"><code class="raw">{view.raw}</code></Disclosure>
        {/if}
      </div>
    </div>
  {/if}

  {#if returnDetails && !editing}
    <div class="problem" transition:slide={slideParams()}>
      <p><strong>One more step on {device.name}.</strong> Copy this device's details. Then open Sync on {device.name}, choose Add an address in the menu beside {thisName || 'this device'}, and paste them.</p>
      <div class="problem-actions">
        <button type="button" class="btn-primary btn-compact" onclick={async () => { copied = await oncopy(); }}>{copied ? 'Copied' : 'Copy details'}</button>
        <button type="button" class="btn-quiet btn-compact" onclick={ondone}>Done</button>
      </div>
    </div>
  {/if}

  {#if editing}
    <div class="problem" transition:slide={slideParams()}>
      <ConnectionEditor {device} onclose={closeEditor} onsaved={() => { closeEditor(); onsaved(); }} />
    </div>
  {/if}
</div>

<style>
  .device { padding: 12px var(--s-4); position: relative; }
  .device-row { align-items: center; display: flex; gap: 14px; }
  .device-icon { align-items: center; background: var(--paper-2); border-radius: var(--r-sm); color: var(--ink-soft); display: flex; flex: 0 0 auto; height: 40px; justify-content: center; width: 40px; }
  .device-main { flex: 1; min-width: 0; }
  .device-name { color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; line-height: 1.4; overflow-wrap: anywhere; }
  .device-state { color: var(--ink-mute); display: flex; flex-wrap: wrap; font-size: var(--fs-small); gap: 0 12px; line-height: 1.5; }
  .state { align-items: center; color: var(--ink-soft); display: inline-flex; gap: 6px; }
  [data-tone='warn'] .state { color: var(--warning); }
  [data-tone='bad'] .state { color: var(--danger); }
  .device-actions { align-items: center; display: flex; flex: 0 0 auto; gap: 4px; margin-right: -6px; }
  .device-actions .icon-btn { height: 32px; width: 32px; }
  .device-actions .icon-btn:disabled { cursor: default; opacity: var(--ui-disabled-opacity); }
  .sync-glyph { display: flex; }
  .sync-glyph.spin { animation: sync-spin 1s linear infinite; }
  .problem { margin-left: 54px; }
  .problem p { color: var(--ink-soft); font-size: 13px; line-height: 1.5; margin: 0; max-width: 60ch; overflow-wrap: anywhere; padding-top: 8px; text-wrap: pretty; }
  .problem strong { color: var(--ink-strong); font-weight: 600; }
  .problem-actions { align-items: flex-start; display: flex; flex-wrap: wrap; gap: 6px 14px; padding: 10px 0 4px; }
  .problem-actions :global(.disclosure) { min-width: 0; }
  .raw { color: var(--ink-mute); display: block; font-family: var(--mono); font-size: var(--fs-caption); line-height: 1.5; overflow-wrap: anywhere; padding: 4px 0; user-select: text; }

  @keyframes sync-spin { to { transform: rotate(360deg); } }
  @media (prefers-reduced-motion: reduce) { .sync-glyph.spin { animation: none; } }
  @container settings-panel (max-width: 440px) {
    .device-actions .icon-btn { height: 44px; width: 44px; }
    .device-actions { gap: 0; margin-right: -10px; }
    .problem { margin-left: 0; }
    .problem-actions :global(.disclosure-trigger) { min-height: 44px; }
  }
</style>
