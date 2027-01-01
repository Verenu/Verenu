<script lang="ts">
  import { onMount } from 'svelte';
  import Dialog from '../components/Dialog.svelte';
  import PairCode from '../components/settings/sync/PairCode.svelte';
  import { phone } from '../phone/phone.svelte';
  import AddDeviceSteps from './AddDeviceSteps.svelte';
  import { AddDevice } from './addDevice.svelte';
  import DevicePicture from './DevicePicture.svelte';

  /** The steps of setup, for someone who is past it. */
  let { onclose }: { onclose: () => void } = $props();

  const add = new AddDevice();
  let body = $state<HTMLElement | null>(null);
  onMount(() => add.open());
  $effect(() => add.watch());
  $effect(() => add.clearCode());
  $effect(() => { if (add.view === 'type') document.getElementById('add-code')?.focus({ preventScroll: true }); });
</script>

<Dialog title={add.heading} width={460} busy={add.busy} class="add-device" onback={add.canGoBack ? add.look : undefined} initialFocus={() => body} {onclose}>
  <div class="body" class:plain={phone.on} bind:this={body} tabindex="-1">
    {#if add.view === 'show'}
      <PairCode code={(add.peer?.code ?? '').slice(0, 6)} label="Pairing code" />
    {:else if add.view === 'type'}
      <PairCode id="add-code" label="Code shown on {add.peerName}" code={add.code} disabled={add.busy} invalid={!!add.codeError} describedby="add-code-note" oncode={(code) => add.type(code)} onsubmit={() => void add.answer(true)} />
    {:else if add.view !== 'tailscale' && add.view !== 'get'}
      <DevicePicture other={add.other} size={112} narrow scene={add.view === 'paired' ? 'linked' : add.view === 'found' ? 'pair' : 'seek'} />
    {/if}
    <AddDeviceSteps {add} finish="Done" onfinish={onclose} />
  </div>
</Dialog>

<style>
  .body { display: grid; gap: 18px; padding-bottom: 8px; color: var(--ink-soft); font-size: 15px; line-height: 1.5; outline: none; }
  .body :global(p) { margin: 0; }
  .body :global(.note) { margin-top: 12px; color: var(--ink-mute); font-size: 13px; }
  .body :global(.note.bad) { color: var(--danger); }
  .body :global(.acts) { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 16px; }
  .plain :global(.acts .main) { flex: 1 1 100%; min-height: 48px; }
</style>
