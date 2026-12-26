<script lang="ts">
  import { fly } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import Disclosure from '../../Disclosure.svelte';
  import Group from '../../Group.svelte';
  import Icon from '../../Icon.svelte';
  import { MOTION_MS, MOTION_PX, listItemCollapse, motionMs, motionPx } from '../../../motion';
  import { isAndroid, isMac } from '../../../platform';
  import type { DiscoveredDevice } from '../../../syncStore.svelte';
  import { deviceIcon } from './deviceState';
  import TailscalePair from './TailscalePair.svelte';

  let { nearby, first, thisName, busyUuid, pairing, detectedIp, port, uuid, onpair, onpaired }: {
    nearby: DiscoveredDevice[];
    /** No device is paired yet, so explain the whole thing. */
    first: boolean;
    thisName: string;
    busyUuid: string;
    pairing: boolean;
    detectedIp: string;
    port: number | undefined;
    uuid: string;
    onpair: (device: DiscoveredDevice) => void;
    onpaired: () => void;
  } = $props();

  let tipsOpen = $state(false);
  let tailscaleOpen = $state(false);
</script>

{#snippet devices()}
  <div class="nearby" data-setting-target="sync-nearby">
    {#each nearby as device (device.uuid)}
      <div class="found" in:fly={{ y: motionPx(MOTION_PX.nudge), duration: motionMs(MOTION_MS.base), easing: cubicOut }} out:listItemCollapse>
        <Icon name={deviceIcon(device.name)} size={20} />
        <span class="found-name" id="sync-found-{device.uuid}">{device.name}</span>
        <button type="button" class="btn-primary btn-compact" aria-describedby="sync-found-{device.uuid}" onclick={() => onpair(device)} disabled={!!busyUuid || pairing}>{busyUuid === device.uuid ? 'Starting…' : 'Pair'}</button>
      </div>
    {:else}
      <div class="looking" role="status"><span class="pulse" aria-hidden="true"></span>Looking for devices on your network</div>
    {/each}
  </div>
{/snippet}

<Group title={first ? 'Pair your first device' : 'Add a device'}>
  {#if first}
    <ol class="steps">
      <li>
        <span class="num" aria-hidden="true">1</span>
        <div><strong>Open Verenu on the other device</strong><p>Keep both devices on the same Wi-Fi or network.</p></div>
      </li>
      <li>
        <span class="num" aria-hidden="true">2</span>
        <div class="wide"><strong>Choose it here</strong>{@render devices()}</div>
      </li>
      <li>
        <span class="num" aria-hidden="true">3</span>
        <div><strong>Type the code there</strong><p>This device shows six digits. The other one asks for them.</p></div>
      </li>
    </ol>
  {:else}
    <div class="compact">{@render devices()}</div>
  {/if}

  <div class="more">
    <Disclosure label="Not showing up?" id="sync-tips" bind:open={tipsOpen}>
      <ul class="tips">
        <li>Keep Verenu open on both devices.{isAndroid ? ' Android can pause it in the background.' : ' A phone can pause it in the background.'}</li>
        <li>Guest and public networks often stop devices from seeing each other.</li>
        <li>Allow Verenu through the firewall on both devices{port ? `, TCP port ${port} here` : ''}.</li>
        {#if isMac}<li>On this Mac, allow Verenu in System Settings, Privacy & Security, Local Network.</li>{/if}
        <li>You can also start from the other device. This one is named {thisName || 'This device'} there.</li>
      </ul>
    </Disclosure>
    <div data-setting-target="sync-tailscale">
      <Disclosure label="Connect through Tailscale" id="sync-setup-panel" bind:open={tailscaleOpen}>
        <TailscalePair {detectedIp} {port} {uuid} {pairing} {onpaired} />
      </Disclosure>
    </div>
  </div>
</Group>

<style>
  .steps { list-style: none; margin: 0; padding: 18px var(--s-4) 14px; }
  .steps li { display: flex; gap: 14px; padding-bottom: 18px; position: relative; }
  .steps li:last-child { padding-bottom: 4px; }
  .steps li:not(:last-child)::before { background: var(--line); bottom: 2px; content: ''; left: 11px; position: absolute; top: 28px; width: 1px; }
  .num { align-items: center; border: 1px solid var(--line-strong); border-radius: 50%; color: var(--ink-strong); display: flex; flex: 0 0 auto; font-size: var(--fs-small); font-variant-numeric: tabular-nums; font-weight: 600; height: 23px; justify-content: center; width: 23px; }
  .steps strong { color: var(--ink-strong); display: block; font-size: var(--fs-body); font-weight: 500; line-height: 23px; }
  .steps p { color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; margin: 1px 0 0; }
  .wide { flex: 1; min-width: 0; }
  .wide .nearby { border: 1px solid var(--line); border-radius: var(--r-sm); margin-top: 8px; }

  .found { align-items: center; color: var(--ink-mute); display: flex; gap: 14px; min-height: 52px; padding: 8px var(--s-4); }
  .found + .found { border-top: 1px solid var(--line-soft); }
  .wide .found { padding: 8px 12px; }
  .found-name { color: var(--ink-strong); flex: 1; font-size: var(--fs-body); font-weight: 500; min-width: 0; overflow-wrap: anywhere; }
  .looking { align-items: center; color: var(--ink-mute); display: flex; font-size: 13px; gap: 14px; line-height: 1.45; min-height: 52px; padding: 8px var(--s-4); }
  .wide .looking { padding: 8px 12px; }
  .pulse { animation: look 1.5s ease-in-out infinite alternate; background: var(--voice); border-radius: 50%; flex: 0 0 auto; height: 8px; margin: 0 6px; width: 8px; }

  .more { border-top: 1px solid var(--line-soft); display: flex; flex-direction: column; padding: 8px var(--s-4); }
  .more :global(.disclosure-trigger) { font-size: var(--fs-small); min-height: 32px; }
  .tips { color: var(--ink-soft); font-size: 13px; line-height: 1.5; margin: 0; padding: 2px 0 8px 18px; }
  .tips li { padding: 2px 0; overflow-wrap: anywhere; }
  .tips li::marker { color: var(--ink-faint); }

  @keyframes look { from { opacity: 1; transform: scale(1); } to { opacity: 0.35; transform: scale(0.7); } }
  @media (prefers-reduced-motion: reduce) { .pulse { animation: none; } }
  @container settings-panel (max-width: 440px) {
    .more :global(.disclosure-trigger) { min-height: 44px; }
    .found .btn-primary { min-height: 40px; padding-inline: 18px; }
  }
</style>
