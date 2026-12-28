<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke, emit } from '../tauri';
  import { appStore } from '../stores';
  import { isAndroid } from '../platform';
  import { openCleanupPromptEditor } from '../stores.svelte';
  import type { ToneId } from '../settings';
  import { splitModelId } from '../components/settings/models';
  import { formatIpcError } from '../errors';
  import { contextsStore, loadContexts, loadStyleDefaults, saveEverywhereStyle } from '../contextsStore.svelte';
  import { everywhereStyle, readsInstructions } from '../contextStyle';
  import { CLEANUP_LEVELS, TONES, writtenExample } from '../styleExamples';
  import Callout from '../components/Callout.svelte';
  import Group from '../components/Group.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import StyleChoices from './contexts/StyleChoices.svelte';

  let error = $state('');

  const everywhere = $derived(contextsStore.contexts.find((context) => context.is_everywhere) ?? null);
  const current = $derived(everywhereStyle(everywhere, contextsStore.defaults));
  const reads = $derived(readsInstructions(current.cleanup));
  // A group with its own AI cleanup still takes its tone from here, even while Everywhere has none.
  const toneInactive = $derived(!reads && !contextsStore.contexts.some((context) => readsInstructions(context.cleanup_intensity ?? '')));

  const cleanupChoices = $derived(CLEANUP_LEVELS.map((level) => ({ ...level, sample: writtenExample(level.id, current.tone) })));
  const toneChoices = $derived(TONES.map((tone) => ({ ...tone, sample: writtenExample(reads ? current.cleanup : 'medium', tone.id) })));

  onMount(() => {
    void loadStyleDefaults().catch(() => {});
    void loadContexts();
  });

  async function choose(change: Parameters<typeof saveEverywhereStyle>[0]) {
    try { await saveEverywhereStyle(change); } catch { /* The shared save message has already said so. */ }
  }

  async function editPrompt(id: string, event: MouseEvent, kind: 'cleanup' | 'tone') {
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    error = '';
    try {
      const modelId = await invoke<string | null>('get_setting', { key: 'cleanup_default_model' });
      const target = splitModelId(modelId ?? 'groq/openai/gpt-oss-20b');
      if (!target) throw new Error('Choose a cleanup model in Settings first.');
      openCleanupPromptEditor(target.provider, target.model, rect,
        kind === 'cleanup' ? id as 'light' | 'medium' | 'high' : null, kind === 'tone' ? id as ToneId : null);
    } catch (reason) { error = formatIpcError(reason, 'Could not open the prompt editor'); }
  }

</script>

<div class={isAndroid ? 'content-inner style-page' : 'in-settings'}>
  {#if isAndroid}<PageHeader title="Style" titleClass="page-h" />{:else}<h2 class="settings-h">Style</h2>{/if}

  {#if error || !appStore.cleanupEnabled || current.cleanup === 'rules'}
    <div class="style-notices">
      {#if error}<Callout severity="error" onDismiss={() => { error = ''; }}>{error}</Callout>{/if}
      {#if !appStore.cleanupEnabled}
        <Callout severity="info" title="Cleanup is turned off" action={{ label: 'Turn cleanup on', onclick: () => emit('open-flow:open-settings-section', 'text') }}>Nothing on this page has an effect until it is on. Your choices are kept.</Callout>
      {/if}
      {#if current.cleanup === 'rules'}
        <Callout severity="info">Your previous Basic cleanup setting is still active on this device. It ignores tone and instructions. Pick a level below to replace it. Basic cannot be chosen again.</Callout>
      {/if}
    </div>
  {/if}

  <div class="style-sections" class:is-off={!appStore.cleanupEnabled} aria-disabled={!appStore.cleanupEnabled} inert={!appStore.cleanupEnabled}>
    <Group title="Cleanup" target="style-cleanup">
      <StyleChoices label="Cleanup" choices={cleanupChoices} value={current.cleanup} onpick={(id) => void choose({ cleanup: id })}
        onedit={(id, event) => void editPrompt(id, event, 'cleanup')} editLabel={(choice) => `Edit ${choice.name} cleanup prompt`} />
    </Group>
    <div class="tone" class:is-off={toneInactive && appStore.cleanupEnabled} inert={toneInactive}>
      <Group title="Tone" target="style-tone">
        {#snippet actions()}{#if !reads && appStore.cleanupEnabled}<span class="unused">{toneInactive ? 'Not used while cleanup is off' : 'Only for groups with their own cleanup'}</span>{/if}{/snippet}
        <StyleChoices label="Tone" choices={toneChoices} value={current.tone} onpick={(id) => void choose({ tone: id })}
          onedit={(id, event) => void editPrompt(id, event, 'tone')} editLabel={(choice) => `Edit ${choice.name} tone instructions`} />
      </Group>
    </div>
  </div>

</div>

<style>
  .style-page { width: min(100%, var(--page-column)); min-width: 0; margin-inline: auto; padding: var(--page-pad-y) var(--page-pad-x) 48px; }
  .style-notices { display: flex; flex-direction: column; gap: var(--s-2); margin-bottom: var(--s-6); }
  .tone { margin-top: 28px; }
  .style-sections, .tone { transition: opacity var(--ui-duration-base) var(--ui-ease-out); }
  .unused { color: var(--ink-mute); font-size: var(--fs-small); }
  .is-off { opacity: 0.45; pointer-events: none; user-select: none; }
</style>
