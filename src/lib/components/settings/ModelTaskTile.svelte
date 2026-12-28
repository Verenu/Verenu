<script lang="ts">
  import { openCleanupPromptEditor, cleanupPromptStore } from '../../stores.svelte';
  import { flip } from 'svelte/animate';
  import { cubicOut } from 'svelte/easing';
  import { MOTION_MS, motionMs, motionPx, menuPop } from '../../motion';
  import { getProviderLogo, getProviderPlate } from '../../setup/ProviderLogos';
  import type { ProviderId } from '../../settings';
  import { customProvider } from '../../customProviders.svelte';
  import {
    providerDisplayLabel,
    qualifiedModelLabel,
    splitModelId,
    type TaskType,
  } from './models';
  import {
    rowForSelection,
    unavailableMessages,
    type LocalControls,
    type PickerContext,
  } from './modelStates';
  import ModelPickerModal from './ModelPickerModal.svelte';
  import Callout from '../Callout.svelte';
  import Icon from '../Icon.svelte';

  let {
    type,
    advancedModelUi,
    enabled = true,
    apiKeyStatus,
    context,
    defaultModel,
    fallbackModels,
    onSelectModel,
    onAddFallback,
    onRemoveFallback,
    onMoveFallback,
    onAddCustomModel,
    onOpenApiKeys,
    local,
  }: {
    type: TaskType;
    advancedModelUi: boolean;
    enabled?: boolean;
    apiKeyStatus: Record<ProviderId, boolean>;
    context: PickerContext;
    defaultModel: string;
    fallbackModels: string[];
    onSelectModel: (type: TaskType, id: string) => void;
    onAddFallback: (type: TaskType, id: string) => void;
    onRemoveFallback: (type: TaskType, id: string) => void;
    onMoveFallback: (type: TaskType, id: string, delta: -1 | 1) => void;
    onAddCustomModel: (type: TaskType, id: string) => void;
    onOpenApiKeys: () => void;
    local: LocalControls;
  } = $props();

  let picker = $state<'select' | 'fallback' | null>(null);
  let pickerOrigin = $state<{ x: number; y: number } | null>(null);

  function openPicker(mode: 'select' | 'fallback', event: MouseEvent) {
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    pickerOrigin = { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
    picker = mode;
  }

  const parsedDefault = $derived(splitModelId(defaultModel));
  const activeRow = $derived(rowForSelection(defaultModel, context));

  const missingKeys = $derived(
    [defaultModel, ...fallbackModels]
      .map((id) => splitModelId(id)?.provider)
      .filter((provider): provider is ProviderId => !!provider)
      .filter((provider) => provider !== 'local' && provider !== 'apple-intelligence')
      .filter((provider, index, all) => all.indexOf(provider) === index)
      .filter((provider) => !apiKeyStatus[provider] && customProvider(provider)?.requires_key !== false),
  );

  const missingKeysMessage = $derived(
    missingKeys.length ? `Missing API keys for: ${missingKeys.map(providerDisplayLabel).join(', ')}` : '',
  );
  const unavailable = $derived(unavailableMessages(type, defaultModel, fallbackModels, context));

  const promptCustomized = $derived(!!cleanupPromptStore.override.trim());

  // A new model rises into the same row. One element is animated in place, so the tile never holds two copies of a model.
  let activeEl = $state<HTMLElement | null>(null);
  let shownModel: string | null = null;
  $effect(() => {
    const next = defaultModel;
    if (shownModel !== null && shownModel !== next) {
      activeEl?.animate?.(
        [
          { opacity: 0, transform: `translate3d(0, ${motionPx(8)}px, 0)` },
          { opacity: 1, transform: 'translate3d(0, 0, 0)' },
        ],
        { duration: motionMs(MOTION_MS.panel), easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
      );
    }
    shownModel = next;
  });

  const title = $derived(type === 'transcription' ? 'Speech model' : 'Cleanup model');

  function chipLabel(id: string): string {
    const parsed = splitModelId(id);
    return parsed ? qualifiedModelLabel(parsed.provider, parsed.model) : id;
  }
</script>

<section class="task-tile" class:is-off={!enabled} data-setting-target={`models-${type}`} aria-label={title}>
  <div class="tile-main">
    <span class="logo" class:plate-bleed={parsedDefault && getProviderPlate(parsedDefault.provider, parsedDefault.model) === 'bleed'} aria-hidden="true">
      {#if parsedDefault}{@html getProviderLogo(parsedDefault.provider, parsedDefault.model)}{/if}
    </span>
    <div class="tile-text">
      <div class="label">{title}{#if !enabled}<span class="ui-badge">Off</span>{/if}</div>
      <div class="desc" bind:this={activeEl}>
        {#if parsedDefault && activeRow}
          <span class="summary-item model-chip" title={parsedDefault.model}>{activeRow.label}</span><span class="summary-item provider-chip">{providerDisplayLabel(parsedDefault.provider)}</span>{#if fallbackModels.length}<span class="summary-item fallback-chip">{fallbackModels.length} {fallbackModels.length === 1 ? 'backup' : 'backups'}</span>{/if}
        {:else}None chosen{/if}
      </div>
    </div>
    <div class="tile-actions">
      {#if type === 'cleanup' && parsedDefault}
        <button class="btn-quiet btn-compact tile-btn" type="button"
          onclick={(event) => openCleanupPromptEditor(parsedDefault.provider, parsedDefault.model, event.currentTarget.getBoundingClientRect())}>Edit prompt{promptCustomized ? ' •' : ''}</button>
      {/if}
      <button class="btn-quiet btn-compact tile-btn add-fallback" type="button" onclick={(event) => openPicker('fallback', event)}>Add backup</button>
      <button class="btn-ghost btn-compact tile-btn tile-btn-primary" type="button" aria-label="Change model" onclick={(event) => openPicker('select', event)}>Change</button>
    </div>
  </div>

  {#if fallbackModels.length}
    <ol class="fallback-list" tabindex="-1" aria-label="Backups, in order">
      {#each fallbackModels as id, index (id)}
        <li class="fallback-chip-item" animate:flip={{ duration: motionMs(MOTION_MS.base), easing: cubicOut }}
          transition:menuPop>
          <span class="chip-index" aria-hidden="true">{index + 1}</span>
          <span class="chip-name" title={chipLabel(id)}>{chipLabel(id)}</span>
          <button class="icon-btn" type="button" disabled={index === 0} aria-label="Move {chipLabel(id)} earlier" onclick={() => onMoveFallback(type, id, -1)}><Icon name="chevronUp" size={14} /></button>
          <button class="icon-btn" type="button" disabled={index === fallbackModels.length - 1} aria-label="Move {chipLabel(id)} later" onclick={() => onMoveFallback(type, id, 1)}><Icon name="chevronDown" size={14} /></button>
          <button class="icon-btn" type="button" aria-label="Remove {chipLabel(id)} from the backups" onclick={() => onRemoveFallback(type, id)}><Icon name="close" size={13} /></button>
        </li>
      {/each}
    </ol>
  {/if}

  {#if enabled && (missingKeysMessage || unavailable.length)}
    <div class="tile-warnings">
      {#if missingKeysMessage}
        <Callout class="warn-banner" severity="warning" compact action={{ label: 'Add API key', onclick: onOpenApiKeys }}>{missingKeysMessage}</Callout>
      {/if}
      {#each unavailable as message (message)}
        <Callout class="warn-banner" severity="warning" compact action={{ label: 'Choose a model', onclick: (event) => openPicker('select', event) }}>{message}</Callout>
      {/each}
    </div>
  {/if}
</section>

{#if picker}
  <ModelPickerModal
    mode={picker}
    origin={pickerOrigin}
    task={type}
    {context}
    {defaultModel}
    {fallbackModels}
    {advancedModelUi}
    onSelect={(id) => onSelectModel(type, id)}
    onAddFallback={(id) => onAddFallback(type, id)}
    onRemoveFallback={(id) => onRemoveFallback(type, id)}
    onAddCustomModel={(id) => onAddCustomModel(type, id)}
    {local}
    onOpenApiKeys={() => {
      picker = null;
      onOpenApiKeys();
    }}
    onClose={() => (picker = null)}
  />
{/if}

<style>
  .task-tile { padding: 11px var(--s-4); border: 1px solid var(--line); border-top-width: 0; background: var(--card); }
  .task-tile:first-child { border-top-width: 1px; border-radius: var(--r-md) var(--r-md) 0 0; border-bottom-color: var(--line-soft); }
  .task-tile:last-child { border-radius: 0 0 var(--r-md) var(--r-md); }
  .tile-main { display: flex; flex-wrap: wrap; align-items: center; gap: var(--s-2) var(--s-3); }
  .logo { display: grid; flex: 0 0 auto; place-items: center; width: 28px; height: 28px; overflow: hidden; border-radius: 7px; color: var(--ink-soft); }
  .logo :global(svg) { width: 20px; height: 20px; }
  .plate-bleed :global(svg) { width: 100%; height: 100%; }
  .is-off .logo, .is-off .desc { opacity: 0.55; }
  .tile-text { flex: 1 1 180px; min-width: 0; }
  .label { display: flex; align-items: center; gap: 8px; }
  .desc { display: flex; flex-wrap: wrap; column-gap: 6px; overflow-wrap: anywhere; }
  .summary-item:not(:first-child)::before { content: '·'; margin-right: 6px; color: var(--ink-faint); }
  .tile-actions { display: flex; flex-wrap: wrap; gap: 4px; }

  .fallback-list { margin: var(--s-2) 0 0 40px; padding: 0; list-style: none; }
  .fallback-list:focus { outline: none; }
  .fallback-list:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; border-radius: var(--r-sm); }
  .fallback-chip-item { display: flex; align-items: center; gap: 4px; min-height: 32px; color: var(--ink-soft); font-size: var(--fs-small); }
  .chip-index { flex: 0 0 14px; color: var(--ink-faint); font-variant-numeric: tabular-nums; }
  .chip-name { flex: 1 1 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .fallback-chip-item .icon-btn:disabled { opacity: 0.3; cursor: default; }
  .tile-warnings { display: grid; gap: 8px; margin-top: 10px; }

  @container settings-panel (max-width: 600px) {
      }
  @container settings-panel (max-width: 480px) {
      .fallback-list { margin-left: 0; }
    .fallback-chip-item { min-height: 40px; }
  }
</style>
