<script lang="ts">
  import { onMount } from 'svelte';
  import { letOthersMute, muteOthers } from '../../../syncMutingSetting.svelte';
  import { syncStore } from '../../../syncStore.svelte';
  import Dialog from '../../Dialog.svelte';
  import MutingRows from './MutingRows.svelte';

  let done = $state<HTMLButtonElement | null>(null);
  const pair = $derived(syncStore.paired);
  const name = $derived(syncStore.status?.peers.find((peer) => peer.uuid === pair?.uuid)?.name || pair?.name);
  const close = () => { syncStore.paired = null; };

  // Pairing changed both on this device.
  onMount(() => { void muteOthers.refresh(); void letOthersMute.refresh(); });
</script>

{#if pair}
  <Dialog
    title="Paired with {name}"
    description={pair.muting ? 'Verenu turned both of these on. They are for all your devices, and you can change them here or in Settings > Sync.' : 'Choose what happens to sound while you dictate. You can change this in Settings > Sync.'}
    closable={false}
    initialFocus={() => done}
    onclose={close}
  >
    <div class="rows"><MutingRows findable={false} /></div>
    {#snippet footer()}<button type="button" class="btn-primary" bind:this={done} onclick={close}>Done</button>{/snippet}
  </Dialog>
{/if}

<style>
  .rows { border: 1px solid var(--line); border-radius: var(--r-sm); }
</style>
