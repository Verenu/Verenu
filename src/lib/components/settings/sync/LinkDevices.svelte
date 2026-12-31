<script lang="ts">
  import { fly } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import { formatSyncError } from '../../../errors';
  import { MOTION_MS, MOTION_PX, listItemCollapse, motionMs, motionPx } from '../../../motion';
  import { refreshSyncStatus, type Introduction } from '../../../syncStore.svelte';
  import { invoke } from '../../../tauri';
  import Icon from '../../Icon.svelte';
  import { phone } from '../../../phone/phone.svelte';
  import { describeLink, deviceIcon } from './deviceState';

  /** Devices that a paired device knows. The same rows on desktop and phone. */
  let { devices }: { devices: Introduction[] } = $props();

  let busy = $state('');
  let failed = $state({ uuid: '', text: '' });

  async function tell(command: 'sync_link_through' | 'sync_decline_link', device: Introduction) {
    if (busy) return;
    busy = device.uuid;
    failed = { uuid: '', text: '' };
    try { await invoke(command, { deviceUuid: device.uuid }); }
    catch (err) { failed = { uuid: device.uuid, text: formatSyncError(err, `Could not link with ${device.name}`) }; }
    await refreshSyncStatus();
    busy = '';
  }
</script>

{#each devices as device (device.uuid)}
  {@const view = describeLink(device)}
  <div class="linkable" in:fly={{ y: motionPx(MOTION_PX.nudge), duration: motionMs(MOTION_MS.base), easing: cubicOut }} out:listItemCollapse>
    <Icon name={deviceIcon(device.name)} size={phone.on ? 22 : 20} />
    <div class="main">
      <div class="name" id="sync-link-{device.uuid}">{device.name}</div>
      <div class="text" class:warn={view.failed} role="status">{view.text}</div>
      {#if failed.uuid === device.uuid}<div class="text bad" role="alert">{failed.text}</div>{/if}
    </div>
    <div class="actions">
      {#if view.action}<button type="button" class="{device.state === 'asks' ? 'btn-primary' : 'btn-ghost'} btn-compact" aria-describedby="sync-link-{device.uuid}" disabled={!!busy} onclick={() => void tell('sync_link_through', device)}>{view.action}</button>{/if}
      {#if !device.quiet}<button type="button" class="icon-btn" title={view.dismiss} aria-label={view.dismiss} disabled={!!busy} onclick={() => void tell('sync_decline_link', device)}><Icon name="close" size={16} /></button>{/if}
    </div>
  </div>
{/each}

<style>
  .linkable { align-items: center; color: var(--ink-mute); display: flex; gap: 14px; min-height: 52px; padding: 10px var(--s-4); }
  .linkable + .linkable { border-top: 1px solid var(--line-soft); }
  .main { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .name { color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; line-height: 1.4; }
  .text { color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; }
  .warn { color: var(--warning); }
  .bad { color: var(--danger); }
  .actions { align-items: center; display: flex; flex: 0 0 auto; gap: 4px; margin-right: -6px; }
  .actions .icon-btn { height: 32px; width: 32px; }
  @container settings-panel (max-width: 440px) {
    .actions .icon-btn { height: 44px; width: 44px; }
  }
  :global(:root[data-phone='true']) .linkable { border: 0; padding: 8px 0; }
  :global(:root[data-phone='true']) .name { font-size: 16px; }
  :global(:root[data-phone='true']) .text { font-size: 14px; margin-top: 2px; }
  :global(:root[data-phone='true']) .actions .icon-btn { height: 48px; width: 44px; }
</style>
