<script lang="ts">
  import type { Snippet } from 'svelte';
  import { isMac } from '../platform';

  let { left, right, children }: { left?: Snippet; right?: Snippet; children: Snippet } = $props();
</script>

<!-- A full-window page over the app for terms and deletion, which nothing may be reached behind. -->
<div class="legal-shell">
  {#if isMac}<div class="drag" data-tauri-drag-region aria-hidden="true"></div>{/if}
  <div class="content scroll-styled"><div class="page">{@render children()}</div></div>
  <div class="actions">
    <div>{@render left?.()}</div>
    <div>{@render right?.()}</div>
  </div>
</div>

<style>
  .legal-shell {
    position: fixed; inset: 0; z-index: 100; display: flex; flex-direction: column; align-items: center; overflow: hidden;
    padding: var(--safe-top) 0 var(--safe-bottom); background: var(--paper);
  }
  .drag { position: absolute; z-index: 1; inset: 0 0 auto; height: 28px; }
  .content { flex: 1; min-height: 0; width: 100%; display: grid; grid-template-columns: minmax(0, 1fr); justify-items: center; overflow-y: auto; }
  .page { width: 100%; max-width: 676px; margin: auto; padding: 30px 28px 22px; box-sizing: border-box; }
  .actions {
    flex-shrink: 0; width: 100%; max-width: 676px; min-height: 80px; padding: 12px 28px 22px; box-sizing: border-box;
    display: flex; align-items: center; justify-content: space-between; gap: 12px;
  }
  @media (max-height: 660px) {
    .page { padding-block: 18px 12px; }
    .actions { min-height: 64px; padding-block: 8px 14px; }
  }
</style>
