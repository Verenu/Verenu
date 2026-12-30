<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { flip } from 'svelte/animate';
  import { fly } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import { formatSyncError } from '../../errors';
  import { MOTION_MS, MOTION_PX, listItemCollapse, motionMs, motionPx, unfold } from '../../motion';
  import PhoneSync from '../../phone/PhoneSync.svelte';
  import { phone } from '../../phone/phone.svelte';
  import { isAndroid } from '../../platform';
  import { openSetupSettings } from '../../settingsNavigation';
  import { SyncMutingSetting } from '../../syncMutingSetting.svelte';
  import { refreshSyncStatus, syncStore, thisDeviceName, type DiscoveredDevice, type PairedDevice } from '../../syncStore.svelte';
  import { invoke } from '../../tauri';
  import Callout from '../Callout.svelte';
  import Dialog from '../Dialog.svelte';
  import Group from '../Group.svelte';
  import Row from '../Row.svelte';
  import Toggle from '../Toggle.svelte';
  import AddDevice from './sync/AddDevice.svelte';
  import DeviceRow from './sync/DeviceRow.svelte';
  import PairCodeDialog from './sync/PairCodeDialog.svelte';
  import SyncStatusCard from './sync/SyncStatusCard.svelte';
  import WhatSyncs from './sync/WhatSyncs.svelte';
  import { describeDevice, deviceIcon, summarize, type NextStep } from './sync/deviceState';

  let deviceName = $state('');
  let nameSaved = $state('');
  let nameBusy = $state(false);
  const muting = new SyncMutingSetting();

  let startingUuid = $state('');
  let syncingUuid = $state('');
  let removing = $state(false);
  let confirmRemove = $state<PairedDevice | null>(null);
  let cancelRemove = $state<HTMLButtonElement | null>(null);
  let editingUuid = $state('');
  let freshPeers = $state<Record<string, true>>({});
  let knownPeers: Set<string> | null = null;

  let message = $state<{ text: string; failed: boolean } | null>(null);
  let messageTimer: ReturnType<typeof setTimeout> | undefined;
  let now = $state(Date.now());
  let online = $state(typeof navigator === 'undefined' || navigator.onLine !== false);

  const status = $derived(syncStore.status);
  const peers = $derived(status?.peers ?? []);
  const nearby = $derived((status?.discovered ?? []).filter((device) => !device.paired));
  const active = $derived(status?.listener_active ?? false);
  const pairing = $derived(status?.pairing ?? null);
  const outgoing = $derived(pairing?.kind === 'outgoing' && pairing.phase !== 'failed' ? pairing : null);
  const failedPairing = $derived(pairing?.phase === 'failed' ? pairing : null);
  const detectedIp = $derived(status?.this_device.tailscale_ips?.[0] ?? '');
  const port = $derived(status?.this_device.port);
  const ownDetails = $derived(detectedIp && port && status ? `verenu-sync://${status.this_device.uuid}@${detectedIp}:${port}` : '');
  const summary = $derived(syncStore.loaded ? summarize(status, now, online) : null);
  const base = () => motionMs(MOTION_MS.base);

  // What syncs is explained once, the first time someone opens this page, and stays one click away.
  const EXPLAINED_KEY = 'verenu-sync-explained';
  let explaining = $state(false);
  let understood = $state<HTMLButtonElement | null>(null);
  let whatSyncs = $state<HTMLButtonElement | null>(null);
  function explained() {
    explaining = false;
    try { localStorage.setItem(EXPLAINED_KEY, '1'); } catch { /* It explains itself again next time. */ }
  }
  onMount(() => {
    let seen = false;
    try { seen = localStorage.getItem(EXPLAINED_KEY) !== null; } catch { /* As above. */ }
    if (seen || phone.on) return;
    // The page lands first, so it is clear what the dialog is about.
    const timer = setTimeout(() => { if (!document.querySelector('[role="dialog"]')) explaining = true; }, 350);
    return () => clearTimeout(timer);
  });

  onMount(() => {
    void refreshSyncStatus().then(() => { deviceName = nameSaved = thisDeviceName(); });
    void muting.load();
    const clock = setInterval(() => (now = Date.now()), 30_000);
    return () => { clearInterval(clock); clearTimeout(messageTimer); };
  });

  // Announce a device that appears after pairing finished on either side.
  $effect(() => {
    if (!status) return;
    const current = peers;
    untrack(() => {
      if (knownPeers) {
        for (const device of current) {
          if (knownPeers.has(device.uuid)) continue;
          freshPeers = { ...freshPeers, [device.uuid]: true };
          say(`Paired with ${device.name}.`);
        }
      }
      knownPeers = new Set(current.map((device) => device.uuid));
    });
  });

  function say(text: string, failed = false) {
    clearTimeout(messageTimer);
    message = { text, failed };
    // Failures stay until they are dismissed, so there is time to read them.
    if (!failed) messageTimer = setTimeout(() => (message = null), 5000);
  }

  /** False when the name was not saved. */
  async function saveName(): Promise<boolean> {
    const name = deviceName.trim();
    if (!name) { deviceName = nameSaved; return true; }
    if (name === nameSaved) return true;
    if (nameBusy) return false;
    nameBusy = true;
    try {
      await invoke('sync_set_device_name', { name });
      deviceName = nameSaved = name;
      await refreshSyncStatus();
      return true;
    } catch (err) {
      deviceName = nameSaved;
      say(formatSyncError(err, 'Could not save this name'), true);
      return false;
    } finally { nameBusy = false; }
  }

  async function startPairing(device: DiscoveredDevice) {
    if (startingUuid) return;
    startingUuid = device.uuid;
    message = null;
    try {
      await invoke<string>('sync_start_pairing', { deviceUuid: device.uuid });
      await refreshSyncStatus();
    } catch (err) {
      say(formatSyncError(err, `Could not start pairing with ${device.name}`), true);
    } finally { startingUuid = ''; }
  }

  /** For a paired device after one of the two got a new key. Nothing is removed. */
  async function pairAgain(device: PairedDevice) {
    if (startingUuid) return;
    startingUuid = device.uuid;
    message = null;
    try { await invoke<string>('sync_pair_again', { deviceUuid: device.uuid }); }
    catch (err) { say(formatSyncError(err, `Could not start pairing with ${device.name}`), true); }
    finally { await refreshSyncStatus(); startingUuid = ''; }
  }

  let restarting = $state(false);
  async function restart() {
    if (restarting) return;
    restarting = true;
    // The card says what is wrong, so a failure needs no second message.
    await invoke('sync_restart').catch(() => {});
    await refreshSyncStatus();
    restarting = false;
  }

  async function cancelPairing() {
    await invoke('sync_cancel_pairing').catch(() => {});
    await refreshSyncStatus();
  }

  async function retryPairing() {
    const target = nearby.find((device) => device.uuid === failedPairing?.peer_uuid);
    const known = peers.find((device) => device.uuid === failedPairing?.peer_uuid);
    await cancelPairing();
    if (known) await pairAgain(known);
    else if (target) await startPairing(target);
  }

  async function syncNow(device: PairedDevice) {
    if (syncingUuid) return;
    syncingUuid = device.uuid;
    let failure: unknown = null;
    try { await invoke('sync_now', { deviceUuid: device.uuid }); } catch (err) { failure = err; }
    await refreshSyncStatus();
    now = Date.now();
    syncingUuid = '';
    // The device's own row explains a lasting problem, so only speak up when it does not.
    const after = peers.find((peer) => peer.uuid === device.uuid);
    if (!failure) return;
    const view = after && describeDevice(after, now);
    if (view?.note) say(view.note);
    else if (!view?.problem) say(formatSyncError(failure, `Could not sync with ${device.name}`), true);
  }

  /** The ones worth asking right now. A device that is off catches up on its own. */
  const reachable = $derived(peers.filter((device) => device.online));
  let syncingAll = $state(false);
  async function syncAll() {
    if (syncingAll || syncingUuid) return;
    syncingAll = true;
    for (const device of reachable) await syncNow(device);
    syncingAll = false;
  }

  function takeStep(device: PairedDevice, step: NextStep) {
    if (step === 'retry') void syncNow(device);
    else if (step === 'pair') void pairAgain(device);
    else if (step === 'remove') confirmRemove = device;
    else openSetupSettings('about');
  }

  async function removeDevice() {
    const device = confirmRemove;
    if (!device) return;
    removing = true;
    try {
      await invoke('sync_remove_device', { deviceUuid: device.uuid });
      if (editingUuid === device.uuid) editingUuid = '';
      confirmRemove = null;
      say(`${device.name} was removed.`);
      await refreshSyncStatus();
    } catch (err) {
      confirmRemove = null;
      say(formatSyncError(err, `Could not remove ${device.name}`), true);
    } finally { removing = false; }
  }

  async function copyDetails(): Promise<boolean> {
    try { await navigator.clipboard.writeText(ownDetails); return true; }
    catch { say(`Could not copy. Open Connect through Tailscale${phone.on ? ' in Add a device' : ' below'} and copy the details there.`, true); return false; }
  }

  function addressSaved(device: PairedDevice) {
    void refreshSyncStatus();
    say(`Address saved. Verenu will try ${device.name} on its own.`);
  }

  /** Right after pairing by address, the other device still needs this one's details. */
  function returnDetails(device: PairedDevice): boolean {
    return !!freshPeers[device.uuid] && !!device.connection_address && !!ownDetails;
  }

  function dismissFresh(uuid: string) {
    const { [uuid]: _done, ...rest } = freshPeers;
    freshPeers = rest;
  }
</script>

<svelte:window ononline={() => (online = true)} onoffline={() => (online = false)} />

{#if phone.on}<h2 class="settings-h">Sync</h2>
{:else}<div class="title"><h2 class="settings-h">Sync</h2><button type="button" class="btn-quiet btn-compact what" bind:this={whatSyncs} aria-haspopup="dialog" onclick={() => (explaining = true)}>What syncs</button></div>{/if}

{#snippet notices()}
  {#if failedPairing}
    <div transition:unfold>
      <Callout
        severity="error"
        title="Could not pair with {failedPairing.peer_name}"
        action={[...nearby, ...peers].some((device) => device.uuid === failedPairing.peer_uuid) ? { label: 'Try again', onclick: () => void retryPairing() } : undefined}
        onDismiss={() => void cancelPairing()}
      >{formatSyncError(failedPairing.error)} You can start again from either device.</Callout>
    </div>
  {/if}
  {#if message}
    <div transition:unfold>
      <Callout severity={message.failed ? 'error' : 'info'} compact onDismiss={() => (message = null)}>{message.text}</Callout>
    </div>
  {/if}
{/snippet}

{#snippet mutingRow()}
  <Row label="Mute my other devices while I dictate" target="sync-muting">
    <Toggle checked={muting.enabled} onchange={(value) => muting.setEnabled(value)} disabled={muting.disabled} label="Synchronous muting" bind:error={muting.flashError} />
    {#snippet below()}
      {#if muting.loadFailed}
        <div class="muting-error" role="alert">Could not load this setting. <button type="button" class="ui-link" onclick={() => muting.load()}>Try again</button></div>
      {:else if muting.saveFailed}
        <div class="muting-error" role="alert">Could not save this setting. Try again.</div>
      {/if}
    {/snippet}
  </Row>
{/snippet}

{#if phone.on}
  <PhoneSync
    {status}
    {summary}
    {peers}
    {nearby}
    {now}
    name={nameSaved}
    {startingUuid}
    {syncingUuid}
    {restarting}
    onrestart={() => void restart()}
    pairing={!!outgoing}
    freshUuid={Object.keys(freshPeers).pop() ?? ''}
    {returnDetails}
    confirming={!!confirmRemove}
    {notices}
    muting={mutingRow}
    onlook={() => { if (!message?.failed) message = null; }}
    onname={(name) => { deviceName = name; return saveName(); }}
    onpair={(device) => void startPairing(device)}
    onpaired={() => void refreshSyncStatus()}
    onsync={(device) => void syncNow(device)}
    onstep={takeStep}
    onsaved={addressSaved}
    ondone={dismissFresh}
    oncopy={copyDetails}
  />
{:else}
<div class="top">
  <SyncStatusCard {summary} count={peers.length} thisIcon={isAndroid ? 'phone' : 'monitor'} otherIcon={peers.length ? deviceIcon(peers[0].name) : 'plus'} syncing={syncingAll || !!syncingUuid} onsync={active && reachable.length ? () => void syncAll() : undefined} {restarting} onrestart={summary?.retry ? () => void restart() : undefined} />

  {@render notices()}
</div>

{#if peers.length}
  <Group title="Your devices" target="sync-paired">
    {#each peers as device (device.uuid)}
      <div class="device-slot" animate:flip={{ duration: base() }} in:fly={{ y: motionPx(MOTION_PX.nudge), duration: base(), easing: cubicOut }} out:listItemCollapse>
        <DeviceRow
          {device}
          {now}
          syncing={syncingUuid === device.uuid}
          blocked={!!syncingUuid || !!startingUuid}
          {removing}
          editing={editingUuid === device.uuid}
          returnDetails={returnDetails(device)}
          thisName={nameSaved}
          onsync={() => void syncNow(device)}
          onstep={(step) => takeStep(device, step)}
          onedit={(open) => (editingUuid = open ? device.uuid : '')}
          onremove={() => (confirmRemove = device)}
          onsaved={() => addressSaved(device)}
          ondone={() => dismissFresh(device.uuid)}
          oncopy={copyDetails}
        />
      </div>
    {/each}
  </Group>
{/if}

{#if syncStore.loaded && active}
  <AddDevice
    {nearby}
    first={!peers.length}
    thisName={nameSaved}
    busyUuid={startingUuid}
    pairing={!!outgoing}
    {detectedIp}
    {port}
    uuid={status?.this_device.uuid ?? ''}
    onpair={(device) => void startPairing(device)}
    onpaired={() => void refreshSyncStatus()}
  />
{/if}

<Group title="This device">
  <Row label="Name" target="sync-this-device" class="name-row">
    <input
      class="ui-input name"
      bind:value={deviceName}
      maxlength={60}
      spellcheck="false"
      autocomplete="off"
      placeholder="This device"
      aria-label="This device's sync name"
      disabled={nameBusy}
      onkeydown={(event) => { if (event.key === 'Enter') event.currentTarget.blur(); }}
      onblur={() => void saveName()}
    />
  </Row>
  {@render mutingRow()}
</Group>
{/if}

{#if explaining}
  <Dialog title="What syncs" width={520} closable={false} initialFocus={() => understood} restoreFocus={() => whatSyncs} onclose={explained}>
    <WhatSyncs />
    {#snippet footer()}<button type="button" class="btn-primary" bind:this={understood} onclick={explained}>I understand</button>{/snippet}
  </Dialog>
{/if}

{#if outgoing}<PairCodeDialog pairing={outgoing} oncancel={() => void cancelPairing()} />{/if}

{#if confirmRemove}
  <Dialog
    title="Remove {confirmRemove.name}?"
    description="The two devices stop syncing. Everything already on them stays. To sync again, pair them again."
    closable={false}
    busy={removing}
    layer={phone.on ? 80 : 70}
    initialFocus={() => cancelRemove}
    onclose={() => (confirmRemove = null)}
  >
    {#snippet footer()}
      <button type="button" class="btn-ghost" bind:this={cancelRemove} disabled={removing} onclick={() => (confirmRemove = null)}>Cancel</button>
      <button type="button" class="btn-danger" disabled={removing} onclick={() => void removeDevice()}>{removing ? 'Removing…' : 'Remove device'}</button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .title { align-items: baseline; display: flex; gap: var(--s-3); justify-content: space-between; }
  /* Its words end where the cards do. */
  .what { margin-right: calc(-1 * var(--s-3)); }
  .top { display: flex; flex-direction: column; gap: var(--s-3); margin-bottom: var(--s-6); }
  .device-slot + .device-slot { border-top: 1px solid var(--line-soft); }
  .name { width: 220px; }
  .muting-error { color: var(--danger); font-size: var(--fs-small); }
  @container settings-panel (max-width: 440px) {
    :global(.ui-row.name-row) { align-items: stretch; display: flex; flex-direction: column; gap: var(--s-2); }
    .name { width: 100%; }
  }
</style>
