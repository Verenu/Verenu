<script lang="ts">
  import type { Snippet } from 'svelte';

  let {
    title = '',
    description = '',
    target,
    flush = false,
    class: className = '',
    actions,
    children,
  }: {
    title?: string;
    description?: string;
    /** `data-setting-target` for Settings search. */
    target?: string;
    /** Skip the card, for content that draws its own surface. */
    flush?: boolean;
    class?: string;
    actions?: Snippet;
    children: Snippet;
  } = $props();

  const headingId = $props.id();
</script>

<section class="ui-group {className}" aria-labelledby={title ? headingId : undefined} data-setting-target={target}>
  {#if title || actions}
    <div class="ui-group-head">
      <div>
        {#if title}<h2 class="ui-group-title" id={headingId}>{title}</h2>{/if}
        {#if description}<p class="ui-group-desc">{description}</p>{/if}
      </div>
      {#if actions}<div class="ui-page-actions">{@render actions()}</div>{/if}
    </div>
  {/if}
  {#if flush}{@render children()}{:else}<div class="ui-card">{@render children()}</div>{/if}
</section>
