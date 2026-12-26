<script lang="ts">
  import type { Snippet } from 'svelte';
  import { countCodePoints } from '../sharedListHelpers';

  let { label, forId, value, limit, optional = false, hint = '', children }: {
    label: string;
    forId: string;
    /** With a limit, shows how much of it is used once it is nearly full. */
    value?: string;
    limit?: number;
    optional?: boolean;
    hint?: string;
    children: Snippet;
  } = $props();

  const used = $derived(countCodePoints(value ?? ''));
</script>

<div class="field">
  <label class="field-label" for={forId}>{label}{#if optional}<span class="field-optional">Optional</span>{/if}</label>
  {#if limit !== undefined && used >= limit * 0.8}<span class="char-count ui-num" class:over={used >= limit}>{used}/{limit}</span>{/if}
  <div class="field-control">{@render children()}</div>
  {#if hint}<p class="field-hint" id="{forId}-hint">{hint}</p>{/if}
</div>

<style>
  .field { display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: baseline; row-gap: 6px; }
  .field + :global(.field) { margin-top: var(--s-4); }
  .field-label { color: var(--ink-strong); font-size: var(--fs-small); font-weight: 500; }
  .field-optional { margin-left: 6px; color: var(--ink-mute); font-weight: 400; }
  .char-count { color: var(--ink-mute); font-size: var(--fs-caption); }
  .char-count.over { color: var(--danger); }
  .field-control, .field-hint { grid-column: 1 / -1; }
  .field-control > :global(.ui-input) { width: 100%; }
  .field-hint { margin: 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.5; text-wrap: pretty; }
</style>
