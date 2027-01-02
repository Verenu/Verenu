<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '../../tauri';
  import { appStore } from '../../stores';
  import { listenForSyncCompletion } from '../../syncStore.svelte';
  import type { CleanupIntensity } from '../../settings';

  let { level }: { level: Exclude<CleanupIntensity, 'none' | 'rules'> } = $props();

  let loaded = $state({ level: '', text: '' });
  const rule = $derived(loaded.level === level ? loaded.text : '');
  let open = $state(false);
  let cut = $state(false);
  let text = $state<HTMLElement>();
  let edits = $state(0);

  onMount(() => {
    const again = () => { edits++; };
    window.addEventListener('verenu:setting-saved', again);
    const heard = listenForSyncCompletion(again);
    return () => {
      window.removeEventListener('verenu:setting-saved', again);
      void heard.then((stop) => stop());
    };
  });

  $effect(() => {
    void [edits, appStore.settingsOpen];
    const intensity = level;
    let current = true;
    void Promise.all([
      invoke<Partial<Record<string, string>> | null>('get_setting', { key: 'style_prompt_instructions' }),
      invoke<string>('get_default_cleanup_prompt', { intensity }),
    ]).then(([own, builtIn]) => { if (current) loaded = { level: intensity, text: own?.[intensity]?.trim() || builtIn || '' }; }).catch(() => { if (current) loaded = { level: intensity, text: '' }; });
    return () => { current = false; };
  });

  $effect(() => {
    if (!text || !rule || open) return;
    const measure = new ResizeObserver(() => { cut = !!text && text.scrollHeight > text.clientHeight + 1; });
    measure.observe(text);
    return () => measure.disconnect();
  });
</script>

{#if rule}
  <div class="rule-text">
    <p class="rule" class:open bind:this={text} data-testid="setup-rule">{rule}</p>
    {#if cut || open}<button type="button" class="ui-link" aria-expanded={open} onclick={() => (open = !open)}>{open ? 'Show less' : 'Show the whole rule'}</button>{/if}
  </div>
{/if}

<style>
  .rule-text { font-size: 12.5px; line-height: 1.5; }
  .rule { max-width: none; margin: 0; color: var(--ink-mute); overflow-wrap: anywhere; user-select: text; -webkit-user-select: text; }
  .rule:not(.open) { display: -webkit-box; overflow: hidden; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; }
</style>
