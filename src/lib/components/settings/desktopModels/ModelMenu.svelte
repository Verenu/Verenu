<script lang="ts">
  import { untrack } from 'svelte';
  import { appleIntelligence, refreshAppleIntelligence } from '../../../appleIntelligence.svelte';
  import { fitMenu } from '../../../menuFit';
  import { menuPop } from '../../../motion';
  import type { ProviderId } from '../../../settings';
  import Dropdown from '../../Dropdown.svelte';
  import Icon from '../../Icon.svelte';
  import { providerDisplayLabel, splitModelId, type TaskType } from '../models';
  import { STEP_NAME, type ModelSettings } from './modelSettings.svelte';
  import ProviderLogo from './ProviderLogo.svelte';

  /**
   * The model of one step: automatic, or one picked by hand, with the backups marked in the same list.
   * tests/smoke/playwright-test-state.cjs finds its parts by class, so `task-tile`, `summary-item`, `model-chip`, `fallback-chip`,
   * `fallback-chip-item`, `add-fallback`, `tile-btn-primary`, `picker-card`, `model-row`, `row-main`, `row-state` and `custom-input` have to stay.
   */
  let { page, step }: { page: ModelSettings; step: TaskType } = $props();

  let open = $state(false);
  let typed = $state('');
  $effect(() => {
    if (!open) typed = '';
    // Someone may have switched it on in System Settings since the page opened.
    else if (step === 'cleanup' && untrack(() => page.appleCleanup)) void refreshAppleIntelligence();
  });

  const name = $derived(STEP_NAME[step]);
  const on = $derived(page.isOn(step));
  const picked = $derived(page.isPicked(step));
  const main = $derived(page.chain(step)[0]);
  /** What really does the step, which is not the chosen model while that one is down or the fastest one starts. */
  const now = $derived(page.now(step));
  const owner = $derived(splitModelId(main)?.provider ?? 'groq');
  const backups = $derived(page.backups(step));

  type Item = { id: string; label: string };
  const groups = $derived.by(() => {
    const found = new Map<ProviderId, Item[]>();
    for (const model of page.options(step)) found.set(model.provider, [...(found.get(model.provider) ?? []), model]);
    const here: Item[] = page.localOptions(step).filter(model => model.here || model.id === main);
    if (step === 'cleanup' && page.appleCleanup) here.push({ id: 'apple-intelligence/system', label: page.label('apple-intelligence/system') });
    if (here.length) found.set('local', here);
    return [...found].map(([provider, models]) => ({ provider, name: provider === 'local' ? 'This computer' : providerDisplayLabel(provider), models }));
  });

  function pick(id: string | null) {
    open = false;
    if (id === null ? !picked && on : picked && on && id === main) return;
    page.pick(step, id);
  }
  function off() {
    open = false;
    if (on) page.turnCleanupOff();
  }
  function onsubmit(event: SubmitEvent) {
    event.preventDefault();
    if (!typed.trim()) return;
    page.pickTyped(step, typed);
    open = false;
  }

  /** Up and down go from model to model. Right reaches the Backup button of a model, left goes back. */
  function onkeydown(event: KeyboardEvent) {
    const at = event.target as HTMLElement;
    const row = at.closest('.model-row');
    if (!row) return;
    const options = [...(event.currentTarget as HTMLElement).querySelectorAll<HTMLElement>('.ui-dropdown-option')];
    const own = row.querySelector<HTMLElement>('.ui-dropdown-option')!;
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    const next = event.key === 'ArrowRight' ? row.querySelector<HTMLElement>('.row-main') : event.key === 'ArrowLeft' ? own
      : step && at !== own ? options[(options.indexOf(own) + step + options.length) % options.length] : null;
    if (!next) return;
    event.preventDefault();
    next.focus();
  }
</script>

{#snippet option(checked: boolean, label: string, onclick: () => void, note = '')}
  <button type="button" class="ui-dropdown-option" class:active={checked} role="menuitemradio" aria-checked={checked} {onclick}><span>{label}</span>{#if note}<span class="note">{note}</span>{/if}</button>
{/snippet}

<div class="pick-row task-tile tile-{step}" data-setting-target="models-{step}">
  <div class="about" data-setting-target={step === 'transcription' ? 'models-backups' : undefined}>
    <span class="name">{name}</span>
    {#if on && page.retired(step)}<span class="bad">Not offered any more</span>{/if}
    {#if on}
      <button type="button" class="ui-link {backups.length ? 'summary-item fallback-chip' : 'add-fallback'}" aria-label={backups.length ? undefined : `Add a backup for ${name.toLowerCase()}`} aria-haspopup="menu" aria-expanded={open} onclick={() => (open = !open)}>{backups.length ? `${backups.length} ${backups.length === 1 ? 'backup' : 'backups'}` : 'Add a backup'}</button>
      <ol class="sr-only" aria-label="Backups, in order">{#each backups as id (id)}<li class="fallback-chip-item">{page.label(id)}, {providerDisplayLabel(splitModelId(id)!.provider)}</li>{/each}</ol>
    {/if}
  </div>
  <Dropdown bind:open closeSelector=".tile-{step}">
    <div class="ui-dropdown picker">
      <button type="button" class="ui-dropdown-trigger tile-btn-primary" aria-label="{name} model: {!on ? 'off' : picked ? page.label(main) : 'automatic'}" aria-haspopup="menu" aria-expanded={open} onclick={() => (open = !open)}>
        <span class="summary-item model-chip">{#if on && picked}<ProviderLogo id={owner} size={18} /><span>{page.label(main)}</span>{:else}<span>{on ? 'Automatic' : 'Off'}</span>{/if}</span>
        <Icon name="chevronDown" size={14} />
      </button>
      {#if open}
        <div class="ui-dropdown-menu picker-card scroll-styled scroll-thumb-elev" use:fitMenu transition:menuPop>
          <div class="ui-dropdown-menu--padded" role="menu" tabindex="-1" aria-label="{name} model" {onkeydown}>
            {@render option(on && !picked, 'Automatic', () => pick(null), 'Recommended')}
            {#if step === 'cleanup'}{@render option(!on, 'Off', off)}{/if}
            {#each groups as group (group.provider)}
              <div class="group" role="group" aria-label={group.name}>
                <div class="head" aria-hidden="true"><ProviderLogo id={group.provider} size={20} />{group.name}</div>
                {#each group.models as model (model.id)}
                  {@const chosen = model.id === main}
                  {@const backup = page.isBackup(step, model.id)}
                  <div class="model-row">
                    {@render option(on && picked && chosen, model.label, () => pick(model.id))}
                    {#if on && (chosen || now.includes(model.id))}<span class="row-state">{now.includes(model.id) ? 'In use' : 'Chosen'}</span>{/if}
                    {#if on && !chosen}<button type="button" class="backup row-main" class:on={backup} role="menuitemcheckbox" aria-checked={backup} aria-label="Use {model.label} as a backup" tabindex="-1" onclick={() => page.setBackup(step, model.id, !backup)}><Icon name="layers" size={13} />Backup</button>{/if}
                  </div>
                {/each}
              </div>
            {/each}
          </div>
          <form class="typed" {onsubmit}><input class="ui-input ui-input--dense custom-input" bind:value={typed} aria-label="{name} model ID" placeholder="Type a model ID" autocomplete="off" autocapitalize="off" spellcheck="false" /></form>
          {#if step === 'cleanup' && page.appleCleanup && !appleIntelligence.status.available}<p class="hint">{appleIntelligence.status.message}</p>{/if}
        </div>
      {/if}
    </div>
  </Dropdown>
</div>

<style>
  .about { display: flex; flex-wrap: wrap; align-items: baseline; gap: 2px 10px; min-width: 0; }
  .about .ui-link { color: var(--ink-mute); font-size: var(--fs-small); text-decoration: none; }
  .about .ui-link:hover { color: var(--ink); text-decoration: underline; }
  .bad { color: var(--danger); font-size: var(--fs-small); font-weight: 500; }

  .picker, .tile-btn-primary { width: 100%; }
  .tile-btn-primary { justify-content: space-between; }
  .tile-btn-primary > :global(svg) { color: var(--ink-mute); }
  .model-chip { display: flex; align-items: center; gap: 8px; min-width: 0; }
  .model-chip > span:last-child { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  .picker-card { width: 340px; max-width: calc(100cqw - 24px); max-height: 400px; overscroll-behavior: contain; }
  .picker-card .ui-dropdown-option { display: flex; flex: 1; align-items: center; gap: 8px; width: 100%; min-width: 0; min-height: 34px; }
  .picker-card .ui-dropdown-option > span:first-child { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .note { flex: none; color: var(--ink-mute); font-size: var(--fs-small); font-weight: 400; }
  .group { display: grid; gap: 2px; margin-top: 4px; padding-top: 4px; border-top: 1px solid var(--line-soft); }
  .head { display: flex; align-items: center; gap: 9px; padding: 6px 10px 4px; color: var(--ink-strong); font-size: var(--fs-small); font-weight: 600; }
  .model-row { display: flex; align-items: center; gap: 4px; min-width: 0; }
  .model-row .ui-dropdown-option { padding-right: 4px; padding-left: 39px; }
  .row-state { flex: none; padding-right: 12px; color: var(--ink-mute); font-size: 12px; }
  .row-state:has(+ .backup) { padding-right: 4px; }
  .backup { display: inline-flex; flex: none; align-items: center; gap: 5px; min-height: 26px; margin-right: 4px; padding: 3px 9px 3px 7px; border: 1px solid var(--line-strong); border-radius: 7px; background: transparent; color: var(--ink-mute); font: inherit; font-size: 12px; font-weight: 500; cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out), border-color var(--ui-duration-fast) var(--ui-ease-out), color var(--ui-duration-fast) var(--ui-ease-out), transform var(--ui-duration-press) var(--ui-ease-out); }
  .backup:hover { border-color: var(--ink-faint); color: var(--ink); }
  .backup:active { transform: scale(0.96); }
  .backup:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
  .backup.on { border-color: transparent; background: var(--paper-3); color: var(--ink-strong); }
  :global(:root[data-theme='dark']) .backup.on { background: var(--line-strong); }
  .backup > :global(svg) { transform: scale(0.88); transition: transform var(--ui-duration-base) var(--ui-ease-spring); }
  .backup.on > :global(svg) { transform: none; }
  .typed { padding: 6px; border-top: 1px solid var(--line-soft); }
  .typed .ui-input { box-sizing: border-box; width: 100%; }
  .hint { margin: 0; padding: 0 10px 8px; color: var(--ink-mute); font-size: var(--fs-small); }
  @container settings-panel (max-width: 600px) { .picker-card { width: 100%; max-width: none; } }
  @media (prefers-reduced-motion: reduce) { .backup, .backup > :global(svg) { transition: none; } }
</style>
