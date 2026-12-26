<script lang="ts">
  import type { Snippet } from 'svelte';
  import Icon from '../../components/Icon.svelte';

  let { label, detail = '', title, onremove, children }: { label: string; detail?: string; title?: string; onremove: () => void; children: Snippet } = $props();
</script>

<span class="target-chip" title={title ?? label}>
  {@render children()}
  <span class="chip-label">{label}{#if detail}<span class="chip-detail">{detail}</span>{/if}</span>
  <button type="button" aria-label={`Remove ${label}`} onclick={onremove}><Icon name="close" size={12} /></button>
</span>

<style>
  .target-chip { display: inline-flex; align-items: center; gap: 7px; min-width: 0; max-width: 280px; height: 30px; padding: 0 5px 0 7px; border-radius: var(--r-sm); outline: 1px solid var(--line); outline-offset: -1px; background: var(--card); color: var(--ink-strong); font-size: 13px; }
  .chip-label { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .chip-detail { margin-left: 5px; color: var(--ink-mute); }
  .target-chip button { display: grid; place-items: center; flex: 0 0 auto; width: 20px; height: 20px; padding: 0; border: 0; border-radius: 5px; background: transparent; color: var(--ink-faint); cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out), color var(--ui-duration-fast) var(--ui-ease-out); }
  .target-chip button:hover { background: var(--control-active); color: var(--ink-strong); }
  .target-chip button:focus-visible { outline: 2px solid var(--accent); outline-offset: 0; }
  :global(:root:has(.app[data-android='true'])) .target-chip { height: 40px; }
  :global(:root:has(.app[data-android='true'])) .target-chip button { width: 32px; height: 32px; }
</style>
