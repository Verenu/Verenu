<script lang="ts">
  import { fly } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import Icon from '../components/Icon.svelte';
  import { deviceIcon } from '../components/settings/sync/deviceState';
  import TailscalePair from '../components/settings/sync/TailscalePair.svelte';
  import { MOTION_MS, MOTION_PX, listItemCollapse, motionMs, motionPx } from '../motion';
  import { shareText } from '../phone/native';
  import { isAndroid, isMac } from '../platform';
  import { syncStore } from '../syncStore.svelte';
  import type { AddDevice } from './addDevice.svelte';
  import { DOWNLOAD_PAGE, QR_PATH, QR_SIZE } from './download';

  /** The words and buttons of the current step. The heading, the picture and the code belong to whoever shows it. */
  let { add, finish, onfinish, onskip }: {
    add: AddDevice;
    /** What the last button says. */
    finish: string;
    onfinish: () => void;
    /** Offers a way out on every step. A dialog has its own. */
    onskip?: () => void;
  } = $props();

  const status = $derived(syncStore.status);
</script>

{#snippet looking(text: string)}<div class="row look" role="status"><span class="dot" aria-hidden="true"></span><span>{text}</span></div>{/snippet}
{#snippet skip(text: string)}{#if onskip}<button type="button" class="btn-quiet main" onclick={onskip}>{text}</button>{/if}{/snippet}
{#snippet failure()}{#if add.failure}<p class="note bad" role="alert">{add.failure}</p>{/if}{/snippet}

<div class="steps" data-testid="add-device" data-view={add.view}>
  {#if add.view === 'start'}
    <p>And what you said is in the history on all of them.</p>
    <div class="acts"><button type="button" class="btn-primary main" data-primary onclick={add.look}>Add a device</button>{@render skip('Just this one')}</div>
  {:else if add.view === 'found'}
    <div>
      {#each add.nearby as device (device.uuid)}
        <div class="row" in:fly={{ y: motionPx(MOTION_PX.nudge), duration: motionMs(MOTION_MS.base), easing: cubicOut }} out:listItemCollapse>
          <Icon name={deviceIcon(device.name)} size={22} /><span id="add-{device.uuid}">{device.name}</span>
          <button type="button" class="btn-primary" data-primary={add.nearby.length === 1 || undefined} aria-label="Pair" aria-describedby="add-{device.uuid}" disabled={!!add.starting} onclick={() => void add.pair(device)}>{add.starting === device.uuid ? 'Starting…' : 'Pair'}</button>
        </div>
      {/each}
    </div>
    {@render failure()}
    <p class="note">Not the one? <button type="button" class="ui-link" onclick={add.get}>It has no Verenu yet</button>, or <button type="button" class="ui-link" onclick={add.tailscale}>use Tailscale</button></p>
    {#if onskip}<div class="acts">{@render skip('Just this one')}</div>{/if}
  {:else if add.view === 'look'}
    <ul>
      <li>Open <b>Settings > Sync</b> there, or this step in its setup</li>
      <li>Same Wi-Fi on both, not a guest network</li>
      {#if add.slow}<li>{#if isMac}Verenu allowed under <b>Local Network</b> in System Settings{:else}Verenu allowed through the firewall on both{/if}</li>{/if}
    </ul>
    {@render looking(add.slow ? 'Still looking' : 'Looking')}
    {@render failure()}
    <div class="acts"><button type="button" class="btn-ghost main" onclick={add.get}>It has no Verenu yet</button>{@render skip('Just this one')}</div>
    <p class="note">On another network? <button type="button" class="ui-link" onclick={add.tailscale}>Use Tailscale</button></p>
  {:else if add.view === 'get'}
    {#if isAndroid}
      <p>On your computer, go to <b class="url">{DOWNLOAD_PAGE}</b>. Windows, macOS and Linux.</p>
    {:else}
      <div class="qr">
        <svg viewBox="-2 -2 {QR_SIZE + 4} {QR_SIZE + 4}" shape-rendering="crispEdges" role="img" aria-label="QR code for {DOWNLOAD_PAGE}"><rect x="-2" y="-2" width="100%" height="100%" fill="#fff" /><path d={QR_PATH} fill="#141312" /></svg>
        <div><strong>Scan with your phone</strong><p>Android, in beta. No iPhone app yet.</p><p>Another computer? <b class="url">{DOWNLOAD_PAGE}</b></p></div>
      </div>
    {/if}
    {@render looking('It shows up here once it is set up')}
    {#if isAndroid || onskip}
      <div class="acts">
        {#if isAndroid}<button type="button" class="btn-ghost main" onclick={() => shareText(`https://${DOWNLOAD_PAGE}`)}>Share the link</button>{/if}
        {@render skip('Do it later')}
      </div>
    {/if}
  {:else if add.view === 'tailscale'}
    <TailscalePair detectedIp={status?.this_device.tailscale_ips?.[0] ?? ''} port={status?.this_device.port} uuid={status?.this_device.uuid ?? ''} pairing={!!add.peer} onpaired={() => void add.started()} />
    {#if onskip}<div class="acts">{@render skip('Just this one')}</div>{/if}
  {:else if add.view === 'show'}
    <p>Verenu is asking for it there.</p>
    {@render looking(add.peer?.phase === 'connecting' ? `Contacting ${add.peerName}` : add.peer?.phase === 'verifying' ? 'Checking the code' : `Waiting for ${add.peerName}`)}
    <div class="acts"><button type="button" class="btn-quiet main" onclick={() => void add.cancel()}>Cancel</button></div>
  {:else if add.view === 'type'}
    <p id="add-code-note" class:bad={!!add.codeError} role={add.codeError ? 'alert' : undefined}>{add.codeError || 'Only pair devices you own. Both will share your words and history.'}</p>
    <div class="acts">
      <button type="button" class="btn-primary main" data-primary disabled={add.busy || add.code.length !== 6} onclick={() => void add.answer(true)}>{add.busy ? 'Pairing…' : 'Pair'}</button>
      <button type="button" class="btn-quiet main" disabled={add.busy} onclick={() => void add.answer(false)}>Not now</button>
    </div>
  {:else}
    <div class="facts">
      {#if add.paired?.muting}<div class="row"><Icon name="volumeOff" size={22} /><span>Talk on one, the other goes quiet</span></div>{/if}
      <div class="row"><Icon name="history" size={22} /><span>Same on both<small>History, vocabulary, snippets, {isAndroid ? 'groups' : 'context groups'}, language and tone</small></span></div>
      <div class="row"><Icon name="lock" size={22} /><span>Stays on each<small>API keys and speech models</small></span></div>
    </div>
    <p class="note">Change it any time in Settings > Sync.</p>
    <div class="acts"><button type="button" class="btn-primary main" data-primary onclick={onfinish}>{finish}</button><button type="button" class="btn-quiet main" onclick={add.look}>Add another</button></div>
  {/if}
</div>

<style>
  .row { display: flex; align-items: center; gap: 14px; min-height: 60px; border-bottom: 1px solid var(--line); color: var(--ink); font-size: 16px; font-weight: 500; }
  .row > :global(svg) { color: var(--ink-mute); }
  .row > span { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .row small { display: block; color: var(--ink-mute); font-size: 14px; font-weight: 400; line-height: 1.4; }
  .row button { flex: none; min-height: 40px; }
  .look { color: var(--ink-mute); font-size: 15px; font-weight: 400; }
  .look > .dot { flex: none; width: 9px; height: 9px; margin: 0 6px; border-radius: 50%; background: var(--voice); animation: look 1.2s ease-in-out 12 alternate; }
  @keyframes look { to { opacity: 0.35; transform: scale(0.7); } }
  .facts .row { align-items: flex-start; min-height: 0; padding: 12px 0; }
  ul { margin: 0; padding: 0; color: var(--ink-soft); font-size: 16px; line-height: 1.45; list-style: none; }
  li { padding: 9px 0; border-bottom: 1px solid var(--line); }
  b { color: var(--ink); font-weight: 500; }
  .url { font-weight: 600; user-select: text; -webkit-user-select: text; }
  .qr { display: flex; align-items: center; gap: 20px; }
  .qr svg { flex: none; width: 132px; height: 132px; border: 1px solid var(--line); border-radius: 10px; }
  .qr strong { display: block; color: var(--ink); font-size: 17px; font-weight: 500; }
  .qr p { font-size: 15px; }
  .qr p + p { margin-top: 8px; }
  .bad { color: var(--danger); }
  @media (prefers-reduced-motion: reduce) { .look > .dot { animation: none; } }
</style>
