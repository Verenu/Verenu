<script lang="ts">
  import { noticeSlide } from '../motion';
  import { portal } from '../portal';
  import Icon from './Icon.svelte';

  /** What just happened, with a way back. It comes in from the bottom edge of the window, like everything the app says on its own. */
  let { text, error = false, busy = false, keys, action, onundo, onclose }: {
    text: string;
    error?: boolean;
    busy?: boolean;
    /** `aria-keyshortcuts` for Undo. */
    keys?: string;
    /** The one thing that follows from what happened. */
    action?: { label: string; onclick: () => void };
    onundo?: () => void;
    onclose?: () => void;
  } = $props();
</script>

<div class="notice" class:error role={error ? 'alert' : undefined} use:portal={document.querySelector<HTMLElement>('.notices')} transition:noticeSlide>
  <span role={error ? undefined : 'status'}>{text}</span>
  {#if action}<button type="button" class="btn-quiet btn-compact action" onclick={action.onclick}>{action.label}</button>{/if}
  {#if onundo}<button type="button" class="btn-quiet btn-compact" aria-keyshortcuts={keys} aria-disabled={busy} onclick={onundo}><Icon name="undo" size={14} />Undo</button>{/if}
  {#if onclose}<button type="button" class="icon-btn" aria-label="Dismiss" onclick={onclose}><Icon name="close" size={14} /></button>{/if}
</div>

<style>
  .notice { display: flex; align-items: center; gap: var(--s-1); width: fit-content; max-width: 100%; min-height: 40px; padding: 4px 6px 4px 14px; border: 1px solid var(--line-strong); border-radius: var(--r-md); background: var(--bg-elev); box-shadow: var(--shadow-popover); color: var(--ink); font-size: var(--fs-small); font-weight: 500; overflow-wrap: anywhere; pointer-events: auto; }
  .notice.error { color: var(--danger); padding-right: 14px; }
  .notice > span { min-width: 0; margin-right: 6px; }
  .notice button { flex: 0 0 auto; }
  .notice .action { color: var(--ink); }
</style>
