<script lang="ts">
  import { untrack } from 'svelte';
  import { customProvider } from '../../../customProviders.svelte';
  import { modelCatalogStore } from '../../../modelCatalogStore.svelte';
  import { openExternal } from '../../../openExternal';
  import type { ProviderId } from '../../../settings';
  import Callout from '../../Callout.svelte';
  import Dialog from '../../Dialog.svelte';
  import Icon from '../../Icon.svelte';
  import { BUILTIN_PROVIDERS, type BuiltinProviderId } from '../builtinProviders';
  import { displayHost } from '../../../customProviderPresets';
  import { modelId, providerDisplayLabel, type TaskType } from '../models';
  import { STEP_NAME, type ModelSettings, type Offered } from './modelSettings.svelte';
  import { STEPS } from './picker';
  import ProviderLogo from './ProviderLogo.svelte';

  /** One provider: its models, more of them, its key, and the way out. */
  let { page, id, restoreFocus, onclose, onkey, onedit, onremove }: {
    page: ModelSettings;
    id: ProviderId;
    restoreFocus?: () => HTMLElement | null;
    onclose: () => void;
    onkey: () => void;
    /** For a provider that was added by address. */
    onedit: () => void;
    onremove: () => void;
  } = $props();

  const MOST = 40;
  const BILLING: Record<BuiltinProviderId, string> = {
    groq: 'Free, with a daily limit',
    google: 'Free. Google may use your recordings.',
    assemblyai: '$50 of free credit',
    openai: 'Not covered by ChatGPT',
    xai: 'Billed by xAI',
    openrouter: 'Billed by OpenRouter',
  };

  const own = $derived(customProvider(id));
  const name = $derived(providerDisplayLabel(id));
  const trouble = $derived(page.trouble(id));
  const builtin = $derived(BUILTIN_PROVIDERS.find(entry => entry.id === id));
  const does = $derived(STEPS.filter(step => builtin?.[step]));
  const kind = (steps: TaskType[]) => steps.map((step, index) => (index ? STEP_NAME[step].toLowerCase() : STEP_NAME[step])).join(', ');

  $effect(() => { const provider = id; untrack(() => page.refreshModels(provider)); });
  const loading = $derived(!!modelCatalogStore.refreshing[id]);

  let query = $state('');
  let fresh = $state('');
  let input = $state<HTMLInputElement | null>(null);

  const text = $derived(query.trim());
  const matches = (model: string, label: string) => text.toLowerCase().split(/\s+/).every(word => `${model} ${label}`.toLowerCase().includes(word));
  /** What was added last comes first, so it is seen to arrive. */
  const models = $derived.by(() => {
    const all = page.modelsOf(id);
    return [...all.filter(model => model.added).reverse(), ...all.filter(model => !model.added)];
  });
  const mine = $derived(models.filter(model => matches(model.id.slice(id.length + 1), model.label)));
  const offered = $derived(own ? [] : page.offered(id));
  const found = $derived.by<Offered[]>(() => {
    if (!text) return [];
    const exact = (row: Offered) => Number(row.model.toLowerCase() === text.toLowerCase());
    return offered.filter(row => !models.some(model => model.id === modelId(id, row.model)) && matches(row.model, row.label)).sort((a, b) => exact(b) - exact(a)).slice(0, MOST);
  });
  /** A model the provider does not list can still be added by its ID. */
  const unlisted = $derived(!!text && !/\s/.test(text) && ![...mine.map(model => model.id.slice(id.length + 1)), ...found.map(row => row.model)].some(model => model.toLowerCase() === text.toLowerCase())
    && (/.\/./.test(text) || !(mine.length + found.length)));

  function add(model: string, steps: TaskType[], label?: string) {
    page.addModel(id, model, steps, label);
    fresh = modelId(id, model);
    query = '';
    input?.focus({ preventScroll: true });
  }
  function onkeydown(event: KeyboardEvent) {
    if (event.key !== 'Enter') return;
    event.preventDefault();
    const [first] = found;
    if (first && (found.length === 1 || first.model.toLowerCase() === text.toLowerCase())) add(first.model, first.steps, first.label);
    else if (unlisted && does.length === 1) add(text, does);
  }
</script>

{#snippet mark()}<ProviderLogo {id} />{/snippet}

{#snippet footer()}
  <span class="note">{own ? displayHost(own.base_url) : builtin ? BILLING[builtin.id] : ''}</span>
  {#if own}<button type="button" class="btn-ghost btn-compact" onclick={onedit}>Edit</button>{:else}<button type="button" class="btn-ghost btn-compact" onclick={onkey}>{trouble?.fix ?? 'Replace key'}</button>{/if}
  <button type="button" class="btn-ghost btn-compact" onclick={onremove}>Remove</button>
{/snippet}

<Dialog title={name} width={420} class="provider" {mark} {footer} initialFocus={() => input} {restoreFocus} {onclose}>
  {#if trouble?.text}
    <div class="trouble">
      <Callout severity={trouble.stops ? 'error' : 'warning'} compact action={trouble.url ? { label: 'Status page', onclick: () => void openExternal(trouble.url!) } : undefined}><strong>{trouble.text}</strong>{trouble.detail ? `. ${trouble.detail}` : ''}</Callout>
    </div>
  {/if}
  {#if !own}
    <div class="find">
      <Icon name="search" size={15} />
      <input bind:this={input} bind:value={query} {onkeydown} class="ui-input" type="text" placeholder="Add a model" aria-label="Add a model from {name}" autocomplete="off" autocapitalize="off" spellcheck="false" />
    </div>
  {/if}
  <ul class="list scroll-styled" class:fixed={!own} aria-label={text ? 'Matches' : 'Models'}>
    {#each mine as model (model.id)}
      <li class="line" class:fresh={fresh === model.id}>
        <span class="name" title={model.id.slice(id.length + 1)}>{model.label}</span>
        <span class="end">{kind(model.steps)}</span>
        {#if model.added}<button type="button" class="icon-btn" aria-label="Remove {model.label}" onclick={() => { page.removeModel(model.id); input?.focus({ preventScroll: true }); }}><Icon name="close" size={13} /></button>{/if}
      </li>
    {/each}
    {#each found as row (row.model)}
      <li><button type="button" class="line" title={row.model} aria-label="Add {row.label}" onclick={() => add(row.model, row.steps, row.label)}>
        <span class="name">{row.label}</span><span class="end">{kind(row.steps)}</span><Icon name="plus" size={15} />
      </button></li>
    {/each}
    {#if unlisted}
      <li class="line"><span class="name">{text}</span>{#each does as step (step)}<button type="button" class="btn-ghost btn-compact" aria-label="Add {text} for {STEP_NAME[step].toLowerCase()}" onclick={() => add(text, [step])}>{STEP_NAME[step]}</button>{/each}</li>
    {:else if text && !mine.length && !found.length}
      <li class="line none" role="status">{loading ? 'Loading models…' : 'No models found'}</li>
    {/if}
  </ul>
</Dialog>

<style>
  .trouble { margin-bottom: 12px; }
  .find { position: relative; color: var(--ink-faint); }
  .find > :global(svg) { position: absolute; top: 12px; left: 13px; pointer-events: none; }
  .find .ui-input { box-sizing: border-box; width: 100%; height: 40px; padding: 0 12px 0 40px; font-size: var(--fs-body); }
  .list { margin: 8px -6px 0; padding: 0 6px; list-style: none; }
  /* The dialog keeps its size while a search finds more or less. */
  .list.fixed { height: 236px; overflow-y: auto; overscroll-behavior: contain; }
  .line { box-sizing: border-box; display: flex; align-items: center; gap: 10px; width: 100%; min-height: 38px; padding: 5px 10px; border: 0; border-radius: 7px; background: none; color: var(--ink); font: inherit; font-size: 13px; text-align: left; }
  button.line { cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  button.line:hover { background: var(--control-hover); }
  button.line:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  button.line > :global(svg) { flex: none; color: var(--ink-faint); }
  button.line:hover > :global(svg) { color: var(--ink); }
  .name { flex: 1; min-width: 0; overflow: hidden; font-weight: 500; text-overflow: ellipsis; white-space: nowrap; }
  .end { flex: none; color: var(--ink-mute); font-size: 12px; }
  .line .icon-btn { width: 24px; height: 24px; margin: 0 -4px 0 -2px; }
  .none { color: var(--ink-mute); }
  .fresh { animation: fresh 1.4s var(--ui-ease-out); }
  @keyframes fresh { 0%, 45% { background: var(--control-active); } }
  .note { flex: 1; min-width: 0; align-self: center; color: var(--ink-mute); font-size: var(--fs-small); text-align: left; }
  @media (prefers-reduced-motion: reduce) { .fresh { animation: none; } }
</style>
