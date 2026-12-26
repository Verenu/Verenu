<script lang="ts">
  import Dialog from '../../Dialog.svelte';
  import type { PairingState } from '../../../syncStore.svelte';
  import PairCode from './PairCode.svelte';

  let { pairing, oncancel }: { pairing: PairingState; oncancel: () => void } = $props();

  let cancel = $state<HTMLButtonElement | null>(null);
  const waiting = $derived(
    pairing.phase === 'verifying' ? 'Checking the code…'
      : pairing.phase === 'connecting' ? `Contacting ${pairing.peer_name}…`
        : `Waiting for ${pairing.peer_name}…`,
  );
</script>

<Dialog title="Pair with {pairing.peer_name}" description="Type this code in Verenu on {pairing.peer_name}." onclose={oncancel} initialFocus={() => cancel}>
  <PairCode code={(pairing.code ?? '').slice(0, 6)} label="Pairing code" />
  <p class="state" role="status"><i class="ui-dot ui-dot--voice" aria-hidden="true"></i>{waiting}</p>
  {#snippet footer()}<button type="button" class="btn-ghost" bind:this={cancel} onclick={oncancel}>Cancel</button>{/snippet}
</Dialog>

<style>
  .state { align-items: baseline; color: var(--ink-mute); display: flex; font-size: 13px; gap: 8px; line-height: 1.45; margin: 16px 0 0; overflow-wrap: anywhere; }
  .state i { animation: pair-pulse 1.1s ease-in-out infinite alternate; transform: translateY(-1px); }
  @keyframes pair-pulse { to { opacity: 0.3; } }
  @media (prefers-reduced-motion: reduce) { .state i { animation: none; } }
</style>
