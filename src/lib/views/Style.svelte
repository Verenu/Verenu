<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke, emit } from '../tauri';
  import { appStore } from '../stores';
  import { openCleanupPromptEditor } from '../stores.svelte';
  import type { ToneId } from '../settings';
  import { splitModelId } from '../components/settings/models';
  import { classifyIpcError, formatIpcError } from '../errors';
  import { contextsStore, EVERYWHERE_ID, loadContexts, loadStyleDefaults, orderedContexts, saveEverywhereStyle } from '../contextsStore.svelte';
  import { everywhereStyle, groupStyle, readsInstructions } from '../contextStyle';
  import { CLEANUP_LEVELS, cleanupName, TONES, toneName, writtenExample } from '../styleExamples';
  import Callout from '../components/Callout.svelte';
  import ContextIcon from '../components/ContextIcon.svelte';
  import Group from '../components/Group.svelte';
  import Icon from '../components/Icon.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import StyleChoices from './contexts/StyleChoices.svelte';

  let error = $state('');

  const everywhere = $derived(contextsStore.contexts.find((context) => context.is_everywhere) ?? null);
  const current = $derived(everywhereStyle(everywhere, contextsStore.defaults));
  const withGroups = $derived(!appStore.legacyFeaturesEnabled);
  const reads = $derived(readsInstructions(current.cleanup));
  // A group with its own AI cleanup still takes its tone from here, even while Everywhere has none.
  const toneInactive = $derived(!reads && !contextsStore.contexts.some((context) => readsInstructions(context.cleanup_intensity ?? '')));

  const cleanupChoices = $derived(CLEANUP_LEVELS.map((level) => ({ ...level, sample: writtenExample(level.id, current.tone) })));
  const toneChoices = $derived(TONES.map((tone) => ({ ...tone, sample: writtenExample(reads ? current.cleanup : 'medium', tone.id) })));

  const changedBy = $derived(orderedContexts(contextsStore.contexts).filter((context) => !context.is_everywhere).flatMap((context) => {
    const { own } = groupStyle(context, current);
    const parts = [own.cleanup && `${cleanupName(own.cleanup)} cleanup`, own.tone && `${toneName(own.tone)} tone`].filter(Boolean);
    return parts.length ? [{ context, text: parts.join(', ') }] : [];
  }));

  onMount(() => {
    void loadStyleDefaults().catch(() => {});
    void loadContexts();
  });

  async function choose(change: Parameters<typeof saveEverywhereStyle>[0]) {
    try { await saveEverywhereStyle(change); } catch (reason) { error = classifyIpcError(reason).message; }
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

  function openGroup(id: number) {
    contextsStore.selectedId = id;
    appStore.currentPage = 'contexts';
  }
</script>

<div class="content-inner style-page">
  <PageHeader title="Style" titleClass="page-h">
    {#if withGroups}How your dictation reads everywhere, unless a context group changes it. Words, snippets, and instructions are on <button type="button" class="ui-link" onclick={() => openGroup(EVERYWHERE_ID)}>Everywhere</button>.
    {:else}How your dictation reads.{/if}
  </PageHeader>

  {#if error || !appStore.cleanupEnabled || !reads}
    <div class="style-notices">
      {#if error}<Callout severity="error" onDismiss={() => { error = ''; }}>{error}</Callout>{/if}
      {#if !appStore.cleanupEnabled}
        <Callout severity="info" title="Cleanup is turned off" action={{ label: 'Turn cleanup on', onclick: () => emit('open-flow:open-settings-section', 'text') }}>Nothing on this page has an effect until it is on. Your choices are kept.</Callout>
      {/if}
      {#if current.cleanup === 'rules'}
        <Callout severity="info">Your previous Basic cleanup setting is still active on this device. Pick a level below to replace it. Basic cannot be chosen again.</Callout>
      {/if}
      {#if !reads}
        <Callout severity="info">Tone and instructions are not used at this cleanup setting.{toneInactive ? '' : ' Groups with their own cleanup still take their tone from here.'}</Callout>
      {/if}
    </div>
  {/if}

  <div class="style-sections" class:is-off={!appStore.cleanupEnabled} aria-disabled={!appStore.cleanupEnabled} inert={!appStore.cleanupEnabled}>
    <Group title="Cleanup" description="How much Verenu rewrites what you said.">
      <StyleChoices label="Cleanup" choices={cleanupChoices} value={current.cleanup} onpick={(id) => void choose({ cleanup: id })}
        onedit={(id, event) => void editPrompt(id, event, 'cleanup')} editLabel={(choice) => `Edit ${choice.name} cleanup prompt`} />
    </Group>
    <div class="tone" class:is-off={toneInactive && appStore.cleanupEnabled} inert={toneInactive}>
      <Group title="Tone" description="The voice it writes in.">
        <StyleChoices label="Tone" choices={toneChoices} value={current.tone} onpick={(id) => void choose({ tone: id })}
          onedit={(id, event) => void editPrompt(id, event, 'tone')} editLabel={(choice) => `Edit ${choice.name} tone instructions`} />
      </Group>
    </div>
  </div>

  {#if withGroups && changedBy.length > 0}
    <div class="changed-by">
      <Group title="Groups that change this">
        {#each changedBy as item (item.context.id)}
          <button type="button" class="ui-row" onclick={() => openGroup(item.context.id)}>
            <span class="group-copy">
              <span class="group-icon" style:color={item.context.color ?? undefined}><ContextIcon icon={item.context.icon} size={16} /></span>
              <span class="group-name" dir="auto">{item.context.name}</span>
            </span>
            <span class="ui-row-control group-what">{item.text}<Icon name="chevronRight" size={14} /></span>
          </button>
        {/each}
      </Group>
    </div>
  {/if}
</div>

<style>
  .style-page { width: min(100%, var(--page-column)); min-width: 0; margin-inline: auto; padding: var(--page-pad-y) var(--page-pad-x) 48px; }
  .style-notices { display: flex; flex-direction: column; gap: var(--s-2); margin-bottom: var(--s-6); }
  .tone, .changed-by { margin-top: 28px; }
  .style-sections, .tone { transition: opacity var(--ui-duration-base) var(--ui-ease-out); }
  .is-off { opacity: 0.45; pointer-events: none; user-select: none; }
  .group-copy { display: flex; align-items: center; gap: 10px; min-width: 0; }
  .group-icon { display: inline-flex; flex: 0 0 auto; color: var(--ink-mute); }
  .group-name { min-width: 0; color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; overflow-wrap: anywhere; }
  .group-what { color: var(--ink-mute); font-size: var(--fs-small); }
</style>
