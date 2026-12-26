<script lang="ts">
  import type { Snippet } from 'svelte';
  import Disclosure from '../Disclosure.svelte';

  /** The long explanation of a setting. The row keeps one sentence; the rest opens on request. */
  let {
    id,
    label = 'Details',
    open = $bindable(false),
    children,
  }: { id: string; label?: string; open?: boolean; children: Snippet } = $props();
</script>

<Disclosure {id} {label} bind:open class="row-details">
  <div class="row-details-body">{@render children()}</div>
</Disclosure>

<style>
  .row-details-body {
    max-width: 68ch;
    padding: 2px 0 4px;
    color: var(--ink-soft);
    font-size: 12px;
    line-height: 1.5;
    text-wrap: pretty;
  }
  .row-details-body :global(p) { margin: 0 0 6px; }
  .row-details-body :global(p:last-child) { margin-bottom: 0; }
  .row-details-body :global(ul) { margin: 0; padding-left: 16px; }
</style>
