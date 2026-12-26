<script lang="ts">
  import AppIcon from './AppIcon.svelte';
  import Icon from './Icon.svelte';
  import { icons } from '../icons';
  import type { ContextSubApp } from '../stores';

  let { subApp, label, size = 16 }: { subApp: Pick<ContextSubApp, 'icon' | 'executable'>; label: string; size?: number } = $props();
  const name = $derived(subApp.icon && subApp.icon in icons ? (subApp.icon as keyof typeof icons) : null);
</script>

{#if name}
  <span class="sub-app-glyph"><Icon {name} {size} /></span>
{:else}
  <AppIcon exe={subApp.executable} {label} {size} />
{/if}

<style>
  .sub-app-glyph {
    display: inline-flex;
    flex: 0 0 auto;
    color: var(--ink-soft);
  }
</style>
