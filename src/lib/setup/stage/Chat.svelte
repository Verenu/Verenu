<script lang="ts">
  import type { LivingMark } from './mark';
  import Writer from './Writer.svelte';

  /** A question from a friend, and an empty reply that the person's own words land in. */
  let { mark, text, onwritten }: { mark: LivingMark; text: string; onwritten: () => void } = $props();
</script>

<div class="chat">
  <p class="them">Are you close? We're about to order.</p>
  <div class="reply" class:filled={text} class:long={text.length > 90} data-testid="setup-words">
    {#if text}
      {#key text}<Writer {text} {mark} auto ondone={onwritten} />{/key}
    {:else}<span class="empty">Your reply</span>{/if}
  </div>
</div>

<style>
  .chat { width: min(100%, clamp(420px, 40vw, 600px)); margin: 0 auto; font-size: clamp(16px, 1.35vw, 20px); line-height: 1.4; }
  .them { width: fit-content; margin: 0 0 12px; padding: 9px 15px; border-radius: 18px 18px 18px 5px; background: var(--paper-3); color: var(--ink); }
  .reply {
    max-height: 7.2em; overflow-y: auto; padding: 11px 18px; border: 1px solid var(--line-strong); border-radius: 23px;
    background: var(--card); color: var(--ink); user-select: text; -webkit-user-select: text;
  }
  .reply.filled { border-color: var(--ink); }
  .reply.long { font-size: 0.86em; }
  .empty { color: var(--ink-faint); }
</style>
