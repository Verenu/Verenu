<script lang="ts">
  import { tick, type Snippet } from 'svelte';
  import { openCleanupPromptEditor, cleanupPromptStore } from '../../stores.svelte';
  import { MOTION_MS, motionMs, motionPx } from '../../motion';
  import type { ProviderId } from '../../settings';
  import { openSetupSettings } from '../../settingsNavigation';
  import { fmtWait } from '../../views/insights/story';
  import Callout from '../Callout.svelte';
  import Icon from '../Icon.svelte';
  import BackupsDialog from './BackupsDialog.svelte';
  import { doerName, type StepRoute } from './dictationRoute';
  import { modelDisplayLabel, splitModelId, type TaskType } from './models';
  import { unavailableMessages, type LocalControls, type PickerContext } from './modelStates';
  import ModelPickerModal from './ModelPickerModal.svelte';

  /** One of the two steps of a dictation on the desktop page: who does it, where that is, and how to change it. */
  let {
    type,
    ready,
    enabled = true,
    able = true,
    idle = false,
    fresh = false,
    coming = false,
    skipped = null,
    turnedDown = [],
    advancedModelUi,
    context,
    model,
    backups,
    runs,
    starters,
    compared = false,
    route,
    wait = null,
    next = null,
    mark,
    local,
    onSelectModel,
    onAddFallback,
    onRemoveFallback,
    onMoveFallback,
    onAddCustomModel,
    onOpenApiKeys,
    onSwitch,
  }: {
    type: TaskType;
    /** The saved choices are in. What changes before that is the page filling in, not a change someone made. */
    ready: boolean;
    enabled?: boolean;
    /** Something could do the step if it were on. */
    able?: boolean;
    /** The step before this one cannot run, so this one gets nothing. */
    idle?: boolean;
    /** Nobody has set anything up, so the built-in choice is not shown as one. */
    fresh?: boolean;
    /** The first model for this step is downloading. */
    coming?: boolean;
    /** Style leaves the words as they are everywhere, or uses its older simple rules, so this step has nothing to do. */
    skipped?: 'off' | 'rules' | null;
    /** Services that did not accept their key. */
    turnedDown?: (string | null)[];
    advancedModelUi: boolean;
    context: PickerContext;
    model: string;
    backups: string[];
    /** The models that can really run, in order. Empty when none can. */
    runs: string[];
    /** Every service that may do this step first. */
    starters: ProviderId[];
    /** The first two models that can run both do the step. */
    compared?: boolean;
    route: StepRoute;
    /** How long the chosen model usually takes, in milliseconds, when that is known. */
    wait?: number | null;
    /** A model that takes over as soon as it is downloaded, and how far that is. */
    next?: { name: string; progress: number | null } | null;
    mark: Snippet<[ProviderId]>;
    local: LocalControls;
    onSelectModel: (type: TaskType, id: string) => void;
    onAddFallback: (type: TaskType, id: string) => void;
    onRemoveFallback: (type: TaskType, id: string) => void;
    onMoveFallback: (type: TaskType, id: string, delta: -1 | 1) => void;
    onAddCustomModel: (type: TaskType, id: string) => void;
    onOpenApiKeys: () => void;
    /** Turns the whole step on or off. */
    onSwitch?: (on: boolean) => void;
  } = $props();

  const speech = $derived(type === 'transcription');
  const labelOf = (id: string) => { const parsed = splitModelId(id); return parsed ? modelDisplayLabel(parsed.provider, parsed.model) : id; };

  const chosen = $derived(splitModelId(model));
  const works = $derived(runs.length > 0);
  /** The chosen model cannot run now. A backup does the step instead, when there is one that can. */
  const out = $derived(enabled && !skipped && !fresh && !runs.includes(model));
  const outText = $derived(chosen?.provider === 'local'
    ? local.models.some(entry => entry.id === chosen.model && entry.is_downloading) ? 'downloading' : 'not downloaded'
    : 'not connected');
  /** What is wrong with the chosen model, in a few words. */
  const wrong = $derived(out ? outText : enabled && !skipped && !fresh && chosen && turnedDown.includes(chosen.provider) ? 'key not accepted' : '');
  /** The key was turned down and nothing else does the step. */
  const stuck = $derived(wrong === 'key not accepted' && runs.every(id => turnedDown.includes(splitModelId(id)?.provider ?? null)));
  /** With nothing connected and nothing downloaded the picker has nothing that works, so the button leads to the choices instead. */
  const pickable = $derived(!fresh || local.models.some(entry => entry.is_downloaded));
  /** Off, and what was chosen for it cannot run, so turning it on starts with a choice. */
  const unset = $derived(!enabled && !able);
  const several = $derived(!compared && starters.length > 1);
  const partner = $derived(compared && !out ? runs.find(id => id !== model) ?? null : null);

  const name = $derived.by(() => {
    if (fresh || !chosen) return 'Not set up';
    if (!enabled) return 'Off';
    if (several) return 'Whichever is fastest';
    const other = partner ? splitModelId(partner)?.provider : null;
    return other && other !== chosen.provider ? `${doerName(chosen.provider)} and ${doerName(other)}` : doerName(chosen.provider);
  });
  const models = $derived(partner ? `${labelOf(model)} and ${labelOf(partner)}` : labelOf(model));
  /** Two model names do not fit. The list of backups has the other one. */
  const brief = $derived(partner ? `${labelOf(model)} and 1 more` : models);

  const reserve = $derived(backups.filter(id => id !== partner));
  const reserveOut = $derived(reserve.filter(id => !runs.includes(id) || turnedDown.includes(splitModelId(id)?.provider ?? null)).length);
  const reserveOutText = $derived(!reserveOut ? '' : reserveOut === reserve.length ? ', not ready' : `, ${reserveOut} not ready`);
  const messages = $derived(enabled ? unavailableMessages(type, model, backups, context) : []);

  let picker = $state<'select' | 'fallback' | null>(null);
  let origin = $state<{ x: number; y: number } | null>(null);
  let ordering = $state(false);
  /** Whose models the list starts with. Without one it has everything. */
  let from = $state<ProviderId | null>(null);
  export function pick(event: MouseEvent, provider: ProviderId) { openPicker('select', event, provider); }
  function openPicker(mode: 'select' | 'fallback', event: MouseEvent, provider: ProviderId | null = null) {
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    origin = { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
    from = provider;
    picker = mode;
  }

  let actionsEl = $state<HTMLElement | null>(null);
  const firstAction = () => actionsEl?.querySelector('button') ?? null;
  function closePicker() {
    const added = picker === 'fallback' && !ordering;
    picker = null;
    // The first backup takes the place of the button that was pressed.
    if (added) setTimeout(() => { if (!document.activeElement || document.activeElement === document.body) firstAction()?.focus({ preventScroll: true }); }, 60);
  }
  /** Turning it on or off swaps the buttons, so the keyboard goes to the one that turns it back. */
  function turn(on: boolean) {
    onSwitch?.(on);
    void tick().then(() => (actionsEl?.querySelector<HTMLElement>('.switch') ?? firstAction())?.focus({ preventScroll: true }));
  }

  // What changed rises into place, so a new speed or service shows which of the two steps it touched.
  let whoEl = $state<HTMLElement | null>(null);
  let whichEl = $state<HTMLElement | null>(null);
  let shown: { who: string; which: string } | null = null;
  $effect(() => {
    if (!ready) return;
    const now = { who: name, which: several ? `${starters.length}` : models };
    const rise = (el: HTMLElement | null) => el?.animate?.(
      [{ opacity: 0.2, transform: `translate3d(0, ${motionPx(8)}px, 0)` }, { opacity: 1, transform: 'none' }],
      { duration: motionMs(MOTION_MS.panel), easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
    );
    if (shown && shown.who !== now.who) rise(whoEl);
    if (shown && shown.which !== now.which) rise(whichEl);
    shown = now;
  });
</script>

<section class="task-tile" class:fresh data-setting-target={`models-${type}`} aria-label={speech ? 'Speech' : 'Cleanup'}>
  <div class="about">
    <h4 class="label">{speech ? 'Speech' : 'Cleanup'}</h4>
    <p class="desc">{speech ? 'Turns your voice into text' : 'Then tidies the text up'}</p>
  </div>

  <button class="who tile-btn-primary" class:dim={(!enabled && able && !next) || skipped} type="button" aria-haspopup={pickable ? 'dialog' : undefined}
    aria-label={unset && !next ? 'Choose what does cleanup. It is off.' : pickable ? `Change the ${speech ? 'speech' : 'cleanup'} model. Now: ${name}${fresh ? '' : several ? `, ${starters.length} services` : `, ${models}`}${wrong ? `, ${wrong}` : ''}`
      : `Choose what does ${speech ? 'speech' : 'cleanup'}. ${coming ? 'It is downloading.' : 'Not set up yet.'}`}
    onclick={(event) => (pickable ? openPicker('select', event) : onOpenApiKeys())}>
    <span class="mark" aria-hidden="true">
      {#if fresh || unset || !chosen}<Icon name={speech ? 'mic' : 'pencil'} size={16} />{:else if several}<Icon name="zap" size={16} />{:else}{@render mark(chosen.provider)}{/if}
    </span>
    <span class="names">
      <span class="provider-chip" bind:this={whoEl}>{name}</span>
      <span class="which" bind:this={whichEl}>
        {#if fresh || !chosen}
          <span class="summary-item">{coming ? 'Downloading' : pickable ? 'Set up below, or pick a model' : 'Choose below where it runs'}</span>
        {:else if next}
          <span class="summary-item model-chip">until {next.name} is here</span>
          {#if next.progress !== null}<span class="summary-item ui-num">{Math.floor(100 * next.progress)}%</span>{/if}
        {:else if unset}
          <span class="summary-item">Nothing is set up for it</span>
        {:else if several}
          <span class="summary-item">of {starters.length} services</span>
        {:else}
          <span class="summary-item model-chip" title={partner ? models : chosen.model}>{brief}</span>
          {#if wrong}<span class="summary-item out" class:bad={stuck}>{wrong}</span>
          {:else if wait && enabled && !skipped && !partner}<span class="summary-item wait" title="How long it usually takes">takes <span class="ui-num">{fmtWait(wait)}</span></span>{/if}
        {/if}
      </span>
    </span>
    <!-- With nothing to pick from it leads down to the choices, so it does not say that it is one. -->
    <span class="change">{#if !fresh && (!unset || next)}Change{:else if pickable}Choose{:else}<Icon name="chevronDown" size={14} />{/if}</span>
  </button>

  {#if !fresh}
    <div class="line">
    <p class="fact">
      {#if !enabled}
        <span>Your words are typed as you said them.</span>
      {:else if skipped}
        <span><strong>Not used now.</strong> {skipped === 'rules' ? 'Style uses its older Basic setting, which needs no model.' : 'Cleanup is off in Style, so no text is sent.'}</span>
      {:else if !works}
        <span>{speech || idle ? 'Nothing is sent anywhere until this works.' : 'Skipped for now. Your words are typed as you said them.'}</span>
      {:else}
        <Icon name={route.place === 'online' ? 'globe' : 'laptop'} size={14} />
        <span><strong>{route.lead}</strong> {route.text}</span>
      {/if}
    </p>
    <div class="actions" bind:this={actionsEl} data-setting-target={speech ? 'models-backups' : undefined}>
      {#if !enabled}
        {#if able}<button class="btn-quiet btn-compact switch" type="button" aria-label="Turn on cleanup" onclick={() => turn(true)}>Turn on</button>{/if}
      {:else if skipped}
        <button class="btn-quiet btn-compact" type="button" onclick={() => openSetupSettings('style')}>Open Style</button>
      {:else}
        {#if reserve.length}
          <button class="btn-quiet btn-compact" type="button" aria-haspopup="dialog" aria-label={`${speech ? 'Speech' : 'Cleanup'}: ${several ? 'other services' : `${reserve.length} ${reserve.length === 1 ? 'backup' : 'backups'}`}${reserveOutText}`} onclick={() => (ordering = true)}>
            <span class="summary-item fallback-chip">{several ? 'Other services' : `${reserve.length} ${reserve.length === 1 ? 'backup' : 'backups'}`}{#if reserveOut}<span class="out">{reserveOutText}</span>{/if}</span>
          </button>
          <ol class="sr-only" aria-label="Backups, in order">
            {#each reserve as id (id)}<li class="fallback-chip-item">{doerName(splitModelId(id)?.provider ?? 'groq')}, {labelOf(id)}</li>{/each}
          </ol>
        {:else}
          <button class="btn-quiet btn-compact add-fallback" type="button" aria-haspopup="dialog" aria-label={`Add a backup for ${speech ? 'speech' : 'cleanup'}`} onclick={(event) => openPicker('fallback', event)}>Add a backup</button>
        {/if}
        {#if !speech && chosen}
          <button class="btn-quiet btn-compact" type="button" onclick={(event) => openCleanupPromptEditor(chosen.provider, chosen.model, event.currentTarget.getBoundingClientRect())}>Edit prompt{cleanupPromptStore.override.trim() ? ' •' : ''}</button>
          <button class="btn-quiet btn-compact switch" type="button" aria-label="Turn off cleanup" onclick={() => turn(false)}>Turn off</button>
        {/if}
      {/if}
    </div>
    </div>
  {/if}

  {#each messages as message (message)}
    <div class="warning"><Callout class="warn-banner" severity="warning" compact action={{ label: 'Choose a model', onclick: (event) => openPicker('select', event) }}>{message}</Callout></div>
  {/each}
</section>

{#if ordering}
  <BackupsDialog
    {type}
    main={several && chosen ? doerName(chosen.provider) : name}
    automatic={several}
    ids={backups}
    {partner}
    ready={runs}
    {turnedDown}
    {local}
    {mark}
    onadd={(event) => openPicker('fallback', event)}
    onremove={(id) => onRemoveFallback(type, id)}
    onmove={(id, delta) => onMoveFallback(type, id, delta)}
    restoreFocus={firstAction}
    onclose={() => (ordering = false)}
  />
{/if}

{#if picker}
  <ModelPickerModal
    mode={picker}
    layer={80}
    mainNote={!enabled || skipped || out ? 'Chosen' : several ? 'Can go first' : 'In use'}
    {origin}
    {from}
    task={type}
    {context}
    defaultModel={fresh ? '' : model}
    fallbackModels={backups}
    {advancedModelUi}
    onSelect={(id) => onSelectModel(type, id)}
    onAddFallback={(id) => onAddFallback(type, id)}
    onRemoveFallback={(id) => onRemoveFallback(type, id)}
    onAddCustomModel={(id) => onAddCustomModel(type, id)}
    {local}
    onOpenApiKeys={() => {
      picker = null;
      ordering = false;
      onOpenApiKeys();
    }}
    onClose={closePicker}
  />
{/if}

<style>
  .task-tile { display: grid; grid-template-columns: minmax(0, 1fr) var(--step-control); align-items: center; gap: 6px var(--s-5); padding: 14px var(--s-4) 8px; }
  .fresh { padding-bottom: 14px; }
  .about { min-width: 0; }
  .label { margin: 0; }
  .desc { margin: 1px 0 0; }

  .who { display: grid; grid-template-columns: 28px minmax(0, 1fr) auto; align-items: center; column-gap: 10px; width: 100%; height: 50px; padding: 0 12px 0 10px; border: 1px solid var(--line-strong); border-radius: var(--r-sm); background: var(--card); color: var(--ink-strong); font: inherit; text-align: left; cursor: pointer; box-shadow: var(--shadow-control); transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  .who:hover { background: var(--control-hover); }
  .who:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .mark { display: grid; place-items: center; width: 28px; height: 28px; color: var(--ink-soft); }
  .names { display: grid; min-width: 0; }
  .provider-chip { overflow: hidden; font-size: var(--fs-body); font-weight: 600; line-height: 19px; text-overflow: ellipsis; white-space: nowrap; }
  .which { display: flex; min-width: 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 17px; white-space: nowrap; }
  .summary-item + .summary-item { flex: none; }
  .summary-item + .summary-item::before { content: '·'; margin: 0 6px; color: var(--ink-faint); }
  .model-chip { min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .out { color: var(--warning); }
  .out.bad { color: var(--danger); }
  .change { color: var(--ink-soft); font-size: var(--fs-small); font-weight: 500; }
  .dim .mark, .dim .which { opacity: 0.55; }

  /* The sentence may run under the control above it, up to the actions at the right edge. */
  .line { display: flex; min-height: 28px; grid-row: 2; grid-column: 1 / -1; align-items: flex-start; justify-content: space-between; gap: var(--s-5); }
  .fact { display: flex; gap: 7px; min-width: 0; margin: 0; padding-top: 5px; color: var(--ink-mute); font-size: var(--fs-small); line-height: 18px; text-wrap: pretty; }
  .fact > :global(svg) { flex: none; margin-top: 2px; }
  .fact strong { color: var(--ink-soft); font-weight: 500; }
  /* The words line up with the edge of the button above them; the hover shape reaches past it. */
  .actions { display: flex; flex: none; margin-right: -11px; }
  .warning { grid-column: 1 / -1; padding-bottom: 6px; }

  @container settings-panel (max-width: 660px) {
    .task-tile { grid-template-columns: minmax(0, 1fr) auto; padding-bottom: 12px; }
    .who { grid-row: 2; grid-column: 1 / -1; }
    .line { display: contents; }
    .fact { grid-row: 3; grid-column: 1 / -1; padding-top: 0; }
    .actions { grid-row: 1; grid-column: 2; align-self: start; margin-top: -4px; }
    .fresh { padding-bottom: 14px; }
  }
  @container settings-panel (max-width: 400px) {
    /* Room for a second line, so a longer sentence for another speed does not push the page down. */
    .fact { min-height: 36px; }
    .actions { flex-wrap: wrap; grid-row: 4; grid-column: 1 / -1; justify-self: start; margin: -6px 0 -4px -11px; }
  }
  @container settings-panel (max-width: 330px) {
    .change, .which > .wait { display: none; }
  }
</style>
