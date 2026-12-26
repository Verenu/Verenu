<script lang="ts">
  import type { Snippet } from 'svelte';

  let {
    title,
    description = '',
    class: className = '',
    titleClass = '',
    actions,
    children,
  }: {
    title: string;
    description?: string;
    class?: string;
    /** Extra class on the heading, for a selector a test relies on. */
    titleClass?: string;
    actions?: Snippet;
    /** Rich description, when plain text is not enough. */
    children?: Snippet;
  } = $props();
</script>

<header class="ui-page-head {className}">
  <div>
    <h1 class="ui-page-title {titleClass}">{title}</h1>
    {#if children}<div class="ui-page-desc">{@render children()}</div>
    {:else if description}<p class="ui-page-desc">{description}</p>{/if}
  </div>
  {#if actions}<div class="ui-page-actions">{@render actions()}</div>{/if}
</header>
