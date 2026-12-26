<script lang="ts">
  import type { Snippet } from 'svelte';
  import Disclosure from '../Disclosure.svelte';
  import { settingsSearchNavigation } from '../../settingsSearch.svelte';

  /** Rows most people never touch. Closed by default, and opened when settings search points at one of them. */
  let { id, targets, open = $bindable(false), children }: {
    id: string;
    targets: string[];
    open?: boolean;
    children: Snippet;
  } = $props();

  $effect(() => {
    const target = settingsSearchNavigation.request?.target;
    if (target && targets.includes(target)) open = true;
  });
</script>

<Disclosure label="More options" {id} class="settings-fold" bind:open>
  {@render children()}
</Disclosure>

<style>
  :global(.settings-fold) { margin-top: var(--s-5); }
</style>
