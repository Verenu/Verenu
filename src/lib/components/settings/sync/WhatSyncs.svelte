<script lang="ts">
  import Disclosure from '../../Disclosure.svelte';
  import Icon from '../../Icon.svelte';

  /** For the phone: without the heading that opens it, and with the names the phone uses. */
  let { plain = false }: { plain?: boolean } = $props();

  const shared = $derived([plain ? 'Groups, words, and snippets' : 'Contexts, vocabulary, and snippets', 'Dictation history and totals', 'Sub-app rules', 'Language, cleanup, and default tone']);
  const local = $derived(['API keys', 'Providers and models', plain ? 'Microphone' : 'Shortcuts and microphone', 'Appearance']);
</script>

{#snippet lists()}
  <div class="lists">
    <div>
      <h3>On every device</h3>
      <ul>{#each shared as item (item)}<li><Icon name="check" size={14} stroke={2} />{item}</li>{/each}</ul>
    </div>
    <div>
      <h3>Only on this device</h3>
      <ul class="local">{#each local as item (item)}<li><Icon name="minus" size={14} stroke={2} />{item}</li>{/each}</ul>
    </div>
  </div>
  <p class="note"><Icon name="lock" size={14} />Encrypted, straight from device to device. If you edit the same thing in two places, the newest edit wins.</p>
{/snippet}

{#if plain}
  <div class="plain">{@render lists()}</div>
{:else}
  <div class="what"><Disclosure label="What syncs" id="what-syncs">{@render lists()}</Disclosure></div>
{/if}

<style>
  .what { margin-top: var(--s-6); }
  .lists { display: grid; gap: 16px 24px; grid-template-columns: 1fr 1fr; padding: 8px 0 14px; }
  h3 { color: var(--ink-mute); font-size: var(--fs-small); font-weight: 500; margin: 0 0 6px; }
  ul { list-style: none; margin: 0; padding: 0; }
  li { align-items: flex-start; color: var(--ink-strong); display: flex; font-size: 13px; gap: 8px; line-height: 1.45; padding: 3px 0; }
  li :global(svg) { color: var(--success); margin-top: 2px; }
  .local li { color: var(--ink-soft); }
  .local li :global(svg) { color: var(--ink-faint); }
  .note { align-items: flex-start; border-top: 1px solid var(--line-soft); color: var(--ink-mute); display: flex; font-size: var(--fs-small); gap: 8px; line-height: 1.5; margin: 0; padding: 11px 0; }
  .note :global(svg) { margin-top: 2px; }
  .plain .lists { grid-template-columns: 1fr; padding-top: 0; }
  .plain h3 { font-size: 14px; }
  .plain li { font-size: 16px; padding: 5px 0; }
  .plain li :global(svg) { margin-top: 5px; }
  .plain .note { font-size: 14px; }
  @container settings-panel (max-width: 440px) { .lists { grid-template-columns: 1fr; } }
</style>
