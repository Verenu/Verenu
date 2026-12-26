<script lang="ts">
  import type { Snippet } from 'svelte';
  import InfoTip from './InfoTip.svelte';

  let {
    label,
    description = '',
    help = '',
    target,
    class: className = '',
    leading,
    below,
    children,
  }: {
    label: string;
    /** One short sentence. Leave it out when the label is enough. */
    description?: string;
    /** Detail most people never need, shown from an info button. */
    help?: string;
    /** `data-setting-target` for Settings search. */
    target?: string;
    class?: string;
    leading?: Snippet;
    /** Content under the row that belongs to it, such as a slider shown when a toggle is on. */
    below?: Snippet;
    /** The control. */
    children?: Snippet;
  } = $props();
</script>

<div class="ui-row {className}" class:has-leading={leading} data-setting-target={target}>
  <div class="row-text">
    {#if leading}<span class="row-leading">{@render leading()}</span>{/if}
    <div class="row-copy">
      <div class="ui-row-label label">{label}{#if help}<InfoTip text={help} label={`About ${label}`} />{/if}</div>
      {#if description}<div class="ui-row-desc desc">{description}</div>{/if}
    </div>
  </div>
  {#if children}<div class="ui-row-control">{@render children()}</div>{/if}
  {#if below}<div class="ui-row-below">{@render below()}</div>{/if}
</div>

<style>
  .row-text { display: flex; align-items: center; gap: 12px; min-width: 0; }
  .row-copy { min-width: 0; }
  .row-leading { display: inline-flex; flex: 0 0 auto; color: var(--ink-mute); }
</style>
