<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { icons } from '../icons';
  import Icon from './Icon.svelte';

  let { icon, title, description = '', children, actions }: {
    icon?: keyof typeof icons;
    title: string;
    description?: string;
    children?: Snippet;
    actions?: Snippet;
  } = $props();
</script>

<div class="empty">
  {#if icon}<span class="empty-icon"><Icon name={icon} size={20} /></span>{/if}
  <p class="empty-title">{title}</p>
  {#if children}<div class="empty-desc">{@render children()}</div>{:else if description}<p class="empty-desc">{description}</p>{/if}
  {#if actions}<div class="empty-actions">{@render actions()}</div>{/if}
</div>

<style>
  .empty { display: flex; flex-direction: column; align-items: center; padding: 48px 24px; text-align: center; }
  .empty-icon { display: grid; place-items: center; width: 44px; height: 44px; margin-bottom: 12px; border-radius: var(--r-md); background: var(--paper-2); color: var(--ink-mute); }
  .empty-title { margin: 0; color: var(--ink-strong); font-size: var(--fs-lead); font-weight: 600; letter-spacing: -0.01em; }
  .empty-desc { margin: 4px 0 0; max-width: 44ch; color: var(--ink-mute); font-size: 13px; line-height: 1.5; text-wrap: balance; }
  .empty-actions { display: flex; gap: 8px; margin-top: 16px; }
</style>
