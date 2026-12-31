<script lang="ts">
  import type { Snippet } from 'svelte';
  import Dialog from '../components/Dialog.svelte';
  import Disclosure from '../components/Disclosure.svelte';
  import Icon from '../components/Icon.svelte';
  import CatchUp from '../components/settings/sync/CatchUp.svelte';
  import ConnectionEditor from '../components/settings/sync/ConnectionEditor.svelte';
  import { REFUSES_MUTE, describeCatchUp, describeDevice, deviceIcon, howToAllowMute, needsAction, relativeTime, shortState, type NextStep, type SyncSummary } from '../components/settings/sync/deviceState';
  import LinkDevices from '../components/settings/sync/LinkDevices.svelte';
  import PairingTips from '../components/settings/sync/PairingTips.svelte';
  import TailscalePair from '../components/settings/sync/TailscalePair.svelte';
  import WhatSyncs from '../components/settings/sync/WhatSyncs.svelte';
  import type { DiscoveredDevice, Introduction, PairedDevice, SyncStatus } from '../syncStore.svelte';
  import { unfold } from '../motion';
  import { haptic } from './native';

  /** Sync on a phone: does it work, which devices, and one way to add another. The rest waits in sheets. */
  let { status, summary, peers, nearby, suggested, linkable, now, mutes, name, startingUuid, syncingUuid, restarting, onrestart, pairing, confirming, notices, muting,
    onlook, onname, onpair, onpaired, onsync, onstep, onsaved }: {
    status: SyncStatus | null;
    summary: SyncSummary | null;
    peers: PairedDevice[];
    nearby: DiscoveredDevice[];
    /** Known through a paired device. */
    suggested: Introduction[];
    /** The same, but not suggested any more. */
    linkable: Introduction[];
    now: number;
    /** This phone mutes the others while it records. */
    mutes: boolean;
    /** What other devices call this one. */
    name: string;
    startingUuid: string;
    syncingUuid: string;
    restarting: boolean;
    /** Starts sync on this phone again. */
    onrestart: () => void;
    /** A pairing code is on screen. */
    pairing: boolean;
    /** The question about removing a device is open above this. */
    confirming: boolean;
    /** What just happened, shown on whatever is in front. */
    notices: Snippet;
    muting: Snippet;
    /** Someone opened a sheet, so good news on the page has been seen. */
    onlook: () => void;
    onname: (name: string) => Promise<boolean>;
    onpair: (device: DiscoveredDevice) => void;
    onpaired: () => void;
    onsync: (device: PairedDevice) => void;
    onstep: (device: PairedDevice, step: NextStep) => void;
    onsaved: (device: PairedDevice) => void;
  } = $props();

  type Sheet = 'add' | 'tips' | 'tailscale' | 'name' | 'what';
  let sheet = $state<Sheet | null>(null);
  let openUuid = $state('');
  let editing = $state(false);
  let draft = $state('');
  let saving = $state(false);
  let nameField = $state<HTMLInputElement | null>(null);

  const ready = $derived(status?.listener_active ?? false);
  const device = $derived(peers.find((peer) => peer.uuid === openUuid) ?? null);
  const view = $derived(device ? describeDevice(device, now) : null);
  const working = $derived(!!device && (syncingUuid === device.uuid || device.state === 'syncing'));
  /** The rows already say when each device last synced. */
  const detail = $derived(summary && (summary.tone === 'quiet' || !ready || (summary.tone === 'warn' && !peers.some((peer) => needsAction(describeDevice(peer, now).tone)))) ? summary.detail : '');
  const adding = $derived(sheet === 'add' || sheet === 'tips' || sheet === 'tailscale');

  // The code takes over from the sheet that asked for it.
  $effect(() => { if (pairing && adding) sheet = null; });
  // So does a device that was paired from the other side.
  let known = 0;
  $effect(() => { if (peers.length > known && adding) sheet = null; known = peers.length; });

  $effect(() => { if (openUuid && !device) openUuid = ''; });

  function open(next: Sheet) {
    haptic('light');
    onlook();
    if (next === 'name') draft = name;
    sheet = next;
  }
  function show(next: PairedDevice) {
    openUuid = next.uuid;
    editing = false;
  }
  async function saveName() {
    if (saving || !draft.trim()) return;
    saving = true;
    if (await onname(draft)) sheet = null;
    saving = false;
  }
</script>

<div class="sync">
  <p class="ph-say" class:bad={summary?.tone === 'bad'} role="status">{summary?.title ?? 'Checking sync…'}{#if detail}<small>{detail}</small>{/if}</p>
  {#if summary?.retry}<button type="button" class="ph-btn main first" disabled={restarting} onclick={() => { haptic('light'); onrestart(); }}>{restarting ? 'Trying…' : summary.retry}</button>{/if}
  {#if !sheet && !device}<div class="notices">{@render notices()}</div>{/if}

  <div data-setting-target="sync-paired">
    {#each peers as peer (peer.uuid)}
      {@const state = describeDevice(peer, now)}
      {@const catchUp = describeCatchUp(peer, now)}
      <button type="button" class="ph-row device" aria-haspopup="dialog" onclick={() => { haptic('light'); onlook(); show(peer); }}>
        <Icon name={deviceIcon(peer.name)} size={22} />
        <span class="ph-row-label">{peer.name}<small class:warn={state.tone === 'warn'} class:bad={state.tone === 'bad'}>{shortState(peer, now)}</small>{#if mutes && peer.refuses_mute}<small class="warn">{REFUSES_MUTE}</small>{/if}{#if catchUp && !catchUp.paused}<span class="bar" transition:unfold><CatchUp view={catchUp} name={peer.name} plain /></span>{/if}</span>
        <Icon name="chevronRight" size={18} />
      </button>
    {/each}
  </div>
  {#if ready && suggested.length}
    <div class="links" data-setting-target="sync-link"><h3>Link directly</h3><LinkDevices devices={suggested} /></div>
  {/if}
  {#if ready}
    <div data-setting-target="sync-nearby">
      {#if peers.length}
        <button type="button" class="ph-row" aria-haspopup="dialog" onclick={() => open('add')}><Icon name="plus" size={22} /><span class="ph-row-label">Add a device</span></button>
      {:else}
        <button type="button" class="ph-btn main first" aria-haspopup="dialog" onclick={() => open('add')}>Add a device</button>
      {/if}
    </div>
  {/if}

  <div class="own">
    <button type="button" class="ph-row" aria-haspopup="dialog" data-setting-target="sync-this-device" onclick={() => open('name')}>
      <span class="ph-row-label">This device's name{#if status?.this_device.shown_as}<small>Shows as {status.this_device.shown_as}, because another has the same name</small>{/if}</span><span class="ph-row-value">{name}</span><Icon name="chevronRight" size={18} />
    </button>
    {@render muting()}
    <button type="button" class="ph-row" aria-haspopup="dialog" onclick={() => open('what')}><span class="ph-row-label">What syncs</span><Icon name="chevronRight" size={18} /></button>
  </div>
</div>

{#if adding}
  <Dialog title="Add a device" description="Open Settings > Sync on both, on the same network." onclose={() => (sheet = null)}>
    <div class="notices">{@render notices()}</div>
    {#each nearby as found (found.uuid)}
      <button type="button" class="ph-option" aria-label="Pair with {found.name}" disabled={!!startingUuid || pairing} onclick={() => { haptic('light'); onpair(found); }}>
        <Icon name={deviceIcon(found.name)} size={22} /><span>{found.name}</span><b>{startingUuid === found.uuid ? 'Starting…' : 'Pair'}</b>
      </button>
    {:else}
      <p class="looking" role="status"><i aria-hidden="true"></i>Looking for devices</p>
    {/each}
    <LinkDevices devices={linkable} />
    <div class="other">
      <button type="button" class="ph-option" aria-haspopup="dialog" onclick={() => open('tips')}><span>Not showing up?</span><Icon name="chevronRight" size={18} /></button>
      <button type="button" class="ph-option" aria-haspopup="dialog" onclick={() => open('tailscale')}><span>Connect through Tailscale<small>For a device on another network</small></span><Icon name="chevronRight" size={18} /></button>
    </div>
  </Dialog>
{/if}

{#if sheet === 'tips'}
  <Dialog title="Not showing up?" layer={80} onclose={() => (sheet = 'add')}><PairingTips port={status?.this_device.port} thisName={name} /></Dialog>
{:else if sheet === 'tailscale'}
  <Dialog title="Connect through Tailscale" layer={80} onclose={() => (sheet = 'add')}>
    <TailscalePair detectedIp={status?.this_device.tailscale_ips?.[0] ?? ''} port={status?.this_device.port} uuid={status?.this_device.uuid ?? ''} {pairing} {onpaired} />
  </Dialog>
{:else if sheet === 'name'}
  <Dialog title="This device's name" description="Your other devices show this name." busy={saving} initialFocus={() => nameField} onclose={() => (sheet = null)}>
    <div class="notices">{@render notices()}</div>
    <input class="ui-input" bind:this={nameField} bind:value={draft} data-autofocus maxlength={60} spellcheck="false" autocomplete="off" enterkeyhint="done" aria-label="This device's sync name" onkeydown={(event) => { if (event.key === 'Enter') void saveName(); }} />
    {#snippet footer()}<button type="button" class="btn-primary" disabled={saving || !draft.trim()} onclick={() => void saveName()}>{saving ? 'Saving…' : 'Save'}</button>{/snippet}
  </Dialog>
{:else if sheet === 'what'}
  <Dialog title="What syncs" onclose={() => (sheet = null)}><WhatSyncs plain /></Dialog>
{/if}

{#if device && view}
  <Dialog
    title={device.name}
    description="{view.label}.{device.last_sync_at ? ` Last synced ${relativeTime(device.last_sync_at, now)}${device.route === 'tailscale' ? ', through Tailscale' : ''}.` : ''}"
    onclose={() => { if (editing) editing = false; else openUuid = ''; }}
  >
    {@const catchUp = describeCatchUp(device, now)}
    {#if !confirming}<div class="notices">{@render notices()}</div>{/if}
    {#if editing}
      <ConnectionEditor {device} onclose={() => (editing = false)} onsaved={() => { editing = false; onsaved(device); }} />
    {:else}
      {#if view.problem}
        {@const problem = view.problem}
        <p class="problem">{problem.cause} {problem.next}</p>
        {#if problem.step !== 'retry'}<button type="button" class="ph-btn main wide" disabled={!!startingUuid} onclick={() => { if (problem.step === 'update' || problem.step === 'pair') openUuid = ''; onstep(device, problem.step); }}>{problem.stepLabel}</button>{/if}
      {/if}
      {#if catchUp}<div class="progress"><CatchUp view={catchUp} name={device.name} /></div>{/if}
      {#if view.note}<p class="problem">{view.note}</p>{/if}
      {#if mutes && device.refuses_mute}<p class="problem">{REFUSES_MUTE}. {howToAllowMute(device.name)}</p>{/if}
      {#if !view.problem || view.problem.step === 'retry'}
        <button type="button" class="ph-btn main wide" disabled={working || !!syncingUuid} onclick={() => { haptic('light'); onsync(device); }}>{working ? 'Syncing…' : view.problem ? view.problem.stepLabel : 'Sync now'}</button>
      {/if}
      <div class="actions">
        <button type="button" class="ph-option" onclick={() => (editing = true)}><span>{device.connection_address ? 'Change address' : 'Add an address'}<small>{device.connection_address || 'To reach it through Tailscale'}</small></span><Icon name="chevronRight" size={18} /></button>
        {#if view.problem?.step !== 'remove'}<button type="button" class="ph-option danger" aria-haspopup="dialog" onclick={() => onstep(device, 'remove')}><span>Remove device</span></button>{/if}
      </div>
      {#if view.problem && view.raw}<Disclosure label="Technical detail" id="sync-error-{device.uuid}"><code class="raw">{view.raw}</code></Disclosure>{/if}
    {/if}
  </Dialog>
{/if}

<style>
  small { display: block; margin-top: 2px; color: var(--ink-mute); font-size: 14px; font-weight: 400; line-height: 1.4; letter-spacing: 0; }
  .ph-say small { margin-top: 6px; font-size: 16px; line-height: 1.45; }
  small.warn { color: var(--warning); }
  small.bad { color: var(--danger); }
  .notices > :global(*) { margin-bottom: 14px; }
  .device { min-height: 68px; }
  .first { width: 100%; margin-bottom: 8px; }
  .links { margin: 10px 0; }
  .links h3 { margin: 0; color: var(--ink-mute); font-size: 14px; font-weight: 500; }
  .own { margin-top: 18px; padding-top: 10px; border-top: 1px solid var(--line); }
  b { color: var(--ink); font-size: 15px; font-weight: 600; }
  .looking { display: flex; align-items: center; gap: 14px; min-height: 56px; margin: 0; color: var(--ink-mute); font-size: 16px; }
  .looking i { width: 8px; height: 8px; margin: 0 7px; border-radius: 50%; background: var(--voice); animation: look 1.5s ease-in-out infinite alternate; }
  .other { margin-top: 8px; padding-top: 8px; border-top: 1px solid var(--line-strong); }
  .bar { display: block; padding-top: 8px; }
  .progress { margin-bottom: 16px; }
  .progress :global(p) { font-size: 15px; }
  .problem { margin: 0 0 14px; font-size: 16px; line-height: 1.5; overflow-wrap: anywhere; }
  .wide { width: 100%; }
  .actions { margin-top: 10px; }
  .raw { display: block; padding: 4px 0 10px; color: var(--ink-mute); font-size: 13px; overflow-wrap: anywhere; user-select: text; }
  @keyframes look { to { opacity: 0.35; transform: scale(0.7); } }
  @media (prefers-reduced-motion: reduce) { .looking i { animation: none; } }
</style>
