<script lang="ts">
  import { onDestroy, tick, untrack } from 'svelte';
  import { customProvider, customProviderStore, type CustomProvider } from '../../../customProviders.svelte';
  import { slideFrom, unfold } from '../../../motion';
  import { openExternal } from '../../../openExternal';
  import type { LocalModelMemoryPolicy, ProviderId } from '../../../settings';
  import { settingsSearchNavigation } from '../../../settingsSearch.svelte';
  import { appStore, cleanupPromptStore, openCleanupPromptEditor } from '../../../stores.svelte';
  import Callout from '../../Callout.svelte';
  import CompactSelect from '../../CompactSelect.svelte';
  import Icon from '../../Icon.svelte';
  import Notice from '../../Notice.svelte';
  import Segmented from '../../Segmented.svelte';
  import Toggle from '../../Toggle.svelte';
  import AddServiceDialog from '../AddServiceDialog.svelte';
  import { BUILTIN_PROVIDERS, type BuiltinProviderId } from '../builtinProviders';
  import ConfirmDialog from '../ConfirmDialog.svelte';
  import { providerDisplayLabel, splitModelId, type TaskType } from '../models';
  import { presetDownload } from '../presetDownload.svelte';
  import { formatModelSize } from '../providerFacts';
  import { serviceNavigation } from '../serviceNavigation.svelte';
  import AddProviderDialog from './AddProviderDialog.svelte';
  import DownloadedModels from './DownloadedModels.svelte';
  import ModelMenu from './ModelMenu.svelte';
  import { ModelSettings, STEP_NAME, type Role } from './modelSettings.svelte';
  import { STEPS, type Priority } from './picker';
  import ProviderDialog from './ProviderDialog.svelte';
  import ProviderLogo from './ProviderLogo.svelte';

  /** Your providers, what each one does now, and one choice between price and accuracy. The rest is automatic, with every model under Advanced options. */
  const page = new ModelSettings();
  onDestroy(page.start());

  const MOST_OWN = 12;
  const PRIORITY: { value: Priority; label: string }[] = [
    { value: 'price', label: 'Price' }, { value: 'balanced', label: 'Balanced' }, { value: 'accuracy', label: 'Accuracy' },
  ];
  const MEMORY: { value: LocalModelMemoryPolicy; label: string }[] = [
    { value: 'unload_immediately', label: 'After every dictation' },
    { value: 'unload_after_5m', label: 'After 5 minutes' },
    { value: 'unload_after_15m', label: 'After 15 minutes' },
    { value: 'keep_loaded', label: 'Never' },
  ];

  // ---- Dialogs ----

  type Open = { kind: 'provider'; id: ProviderId } | { kind: 'key'; id: BuiltinProviderId | null; replace: boolean } | { kind: 'remove'; id: ProviderId } | { kind: 'files' };
  let dialog = $state.raw<Open | null>(null);
  let services = $state<ReturnType<typeof AddServiceDialog>>();
  /** The provider the details dialog was opened for. Null while it adds a new one. */
  let editing: ProviderId | null = null;
  let root = $state<HTMLElement | null>(null);
  const isBuiltin = (id: ProviderId): id is BuiltinProviderId => BUILTIN_PROVIDERS.some(entry => entry.id === id);
  const firstRun = $derived(!page.providers.length && !page.localOn);

  const rowOf = (id: ProviderId | null) => root?.querySelector<HTMLElement>(`[data-row="${id}"] .hit`) ?? root?.querySelector<HTMLElement>('[data-row="add"]') ?? null;
  /** A dialog gives the keyboard back to the row it was about, or to the last row when that one is gone. */
  const backTo = (id: ProviderId | null) => () => rowOf(id);

  function openKey(id: BuiltinProviderId | null, replace = false) { dialog = { kind: 'key', id, replace }; }
  function fix(id: ProviderId) {
    if (isBuiltin(id)) return openKey(id, page.connected.includes(id));
    const own = customProvider(id);
    if (!own) return;
    dialog = null;
    editing = id;
    services?.edit(own as CustomProvider);
  }
  async function remove(id: ProviderId) {
    dialog = null;
    await page.removeProvider(id);
    // The row is on its way out and would take the keyboard with it.
    if (!page.providers.includes(id) && (document.activeElement === document.body || rowOf(id) === document.activeElement)) rowOf(null)?.focus({ preventScroll: true });
  }

  // ---- Ways in from other places ----

  let handled = -1;
  $effect(() => {
    const { id, nonce } = serviceNavigation;
    if (!page.hydrated || nonce === handled) return;
    const first = handled < 0;
    handled = nonce;
    if (!id && first) return;
    untrack(() => show(id));
  });
  function show(id: string | null) {
    if (id && id !== 'local') dialog = page.connected.includes(id as ProviderId) ? { kind: 'provider', id: id as ProviderId } : { kind: 'key', id: isBuiltin(id as ProviderId) ? id as BuiltinProviderId : null, replace: false };
    else void tick().then(() => rowOf(id as ProviderId)?.focus());
  }

  const ADVANCED = ['advanced-models', 'models-transcription', 'models-cleanup', 'models-backups', 'models-automatic', 'models-strategy', 'models-prompt', 'models-memory', 'models-folder'];
  const target = $derived(settingsSearchNavigation.request?.target ?? '');
  const wanted = $derived(target.startsWith('api-key-') ? target.slice('api-key-'.length) as ProviderId : null);
  let asked: ProviderId | null = null;
  $effect(() => {
    if (ADVANCED.includes(target) && !page.advanced) void page.setAdvanced(true);
    // Settings first scrolls to the row and takes the keyboard there. The dialog opens after that.
    if (wanted) asked = wanted;
    else if (asked && page.hydrated) {
      const id = asked;
      asked = null;
      untrack(() => show(id));
    }
  });

  // ---- What each row says ----

  const roleKey = (row: ProviderId, role: Role) => `${row} ${role.step}`;
  const rows = $derived(new Map([...page.providers, 'local' as ProviderId].map(id => [id, page.roles(id)])));
  /** Speech and Cleanup slide over to whatever takes over. They do not while several providers share a step. */
  let spots = new Map<TaskType, { row: string; rect: DOMRect }>();
  const tags = () => [...root?.querySelectorAll<HTMLElement>('[data-role]') ?? []];
  const doing = $derived([...rows].flatMap(([id, roles]) => roles.map(role => roleKey(id, role))).join());
  $effect.pre(() => {
    void doing;
    spots = new Map(tags().map(tag => [tag.dataset.role as TaskType, { row: tag.dataset.of!, rect: tag.getBoundingClientRect() }]));
  });
  $effect(() => {
    void doing;
    const now = tags();
    for (const tag of now) {
      const before = spots.get(tag.dataset.role as TaskType);
      if (before && before.row !== tag.dataset.of && now.filter(other => other.dataset.role === tag.dataset.role).length === 1) slideFrom(tag, before.rect, { resize: false });
    }
  });
  const MEANING: Record<TaskType, string> = { transcription: 'Turns your voice into text.', cleanup: 'Tidies up the text.' };
  const say = (roles: Role[]) => roles.map(role => `${STEP_NAME[role.step]}${role.model ? `, ${role.model}` : ''}`).join('. ');
  const missing = $derived(page.gaps.length === 2 ? '' : page.gaps.map(step => `No ${STEP_NAME[step].toLowerCase()} yet`).join());

  const canGetLocal = $derived(!!(page.offline.transcription || page.offline.cleanup));
  const percent = $derived(Math.round(presetDownload.progress * 100));
  const localFiles = $derived(STEPS.some(step => page.localOptions(step).some(model => model.here)));

  let foldButton = $state<HTMLElement | null>(null);
  function backToAutomatic() {
    // The button that was pressed goes away with what it undid.
    foldButton?.focus({ preventScroll: true });
    page.backToAutomatic();
  }

  function editPrompt(event: MouseEvent) {
    const main = splitModelId(page.chain('cleanup')[0]);
    if (main) openCleanupPromptEditor(main.provider, main.model, (event.currentTarget as HTMLElement).getBoundingClientRect());
  }
</script>

{#snippet tag(row: ProviderId, role: Role)}
  <span class="role" data-role={role.step} data-of={row}>{STEP_NAME[role.step]}{#if role.model}<em>{role.model}</em>{/if}</span>
{/snippet}

{#snippet offlineModel(step: TaskType)}
  {@const options = page.localOptions(step).map(model => ({ value: model.id, label: model.label, description: model.here ? undefined : `${formatModelSize(model.sizeMb)} download` }))}
  {@const all = step === 'cleanup' && page.appleCleanup ? [...options, { value: 'apple-intelligence/system', label: page.label('apple-intelligence/system'), description: undefined }] : options}
  <div class="pick-row">
    <span class="name">Offline {STEP_NAME[step].toLowerCase()}</span>
    <div class="select" inert={page.downloading}>
      <CompactSelect value={page.localModel(step) ?? ''} options={all} display={page.localModel(step) ? undefined : 'Not set'} label="Offline {STEP_NAME[step].toLowerCase()} model" menuId="offline-{step}-menu" width={300} onchange={(id) => page.pickLocal(step, id)} />
    </div>
  </div>
{/snippet}

<div class="top">
  <h2 class="settings-h">Models &amp; providers</h2>
  {#if !appStore.isOnline}<span class="offline" role="status"><Icon name="wifiOff" size={15} />No internet</span>{/if}
</div>

{#if page.conflict}
  <div class="conflict">
    <Callout severity="warning" role="alert" action={{ label: 'Reload model settings', onclick: () => void page.reload() }}>Model settings changed outside this screen. Reload to use the latest settings; unsaved selections here will be discarded.</Callout>
  </div>
{/if}

<div class="models-body" class:hydrating={!page.hydrated} class:stale={page.conflict} inert={page.conflict || !page.hydrated} bind:this={root}>
  {#if page.providers.length}
    <div class="ui-card line-card" data-setting-target="models-active">
      <span class="name" title="What matters more when Verenu chooses your speech model">Priority</span>
      <Segmented value={page.priority ?? ''} options={PRIORITY} label="Priority" disabled={!page.canPrioritize} onchange={(value) => page.setPriority(value as Priority)} />
    </div>
  {/if}

  {#if firstRun}<p class="start">Connect a provider to dictate{canGetLocal ? ', or download models that work offline' : ''}.</p>{/if}
  <div class="ui-card" data-setting-target="models-status">
    {#each page.providers as id (id)}
      {@const roles = rows.get(id) ?? []}
      {@const trouble = page.trouble(id)}
      {@const name = providerDisplayLabel(id)}
      {@const backup = !roles.length && !trouble && page.backsUp(id)}
      <div class="provider" class:out={trouble?.stops} data-row={id} data-setting-target="api-key-{id}" transition:unfold>
        <button type="button" class="hit" aria-haspopup="dialog" aria-label={[name, trouble?.text, say(roles), backup && 'Backup'].filter(Boolean).join('. ')} title={roles.map(role => MEANING[role.step]).join(' ') || undefined} onclick={() => (dialog = { kind: 'provider', id })}></button>
        <span class="logo"><ProviderLogo {id} /></span>
        <span class="name">{name}</span>
        <span class="side">
          {#if trouble?.text}<span class="idle bad">{trouble.text}</span>{/if}
          {#each roles as role (role.step)}{@render tag(id, role)}{/each}
          {#if backup}<span class="idle">Backup</span>{/if}
          {#if trouble?.fix}<button type="button" class="btn-ghost btn-compact" aria-label="{trouble.fix} for {name}" onclick={() => fix(id)}>{trouble.fix}</button>{/if}
        </span>
        <span class="more"><Icon name="more" size={16} /></span>
      </div>
    {/each}
    {#if firstRun}
      <div class="provider" data-row="groq">
        <span class="logo"><ProviderLogo id="groq" /></span>
        <span class="name">Groq</span>
        <span class="idle">Free</span>
        <button type="button" class="btn-primary btn-compact" onclick={() => { openKey('groq'); void openExternal(BUILTIN_PROVIDERS[0].keyUrl); }}>Get a key</button>
      </div>
    {/if}
    <button type="button" class="provider add" data-row="add" data-setting-target={wanted && !page.providers.includes(wanted) ? `api-key-${wanted}` : 'custom-providers'} aria-haspopup="dialog" onclick={() => openKey(null)}>
      <span class="logo plus"><Icon name="plus" size={17} /></span>
      <span class="name">Add provider</span>
      {#if missing && page.providers.length}<span class="idle">{missing}</span>{/if}
    </button>
  </div>

  {#if canGetLocal || page.localOn || page.downloading}
    {@const roles = rows.get('local') ?? []}
    {@const trouble = page.trouble('local')}
    <div class="ui-card" data-setting-target="model-presets">
      <div class="provider" data-row="local" data-setting-target="models-offline">
        <span class="logo"><ProviderLogo id="local" /></span>
        <span class="name">This computer</span>
        {#if page.downloading}
          <span class="idle">{percent}%</span>
          <span class="bar" role="progressbar" aria-label="Downloading" aria-valuemin="0" aria-valuemax="100" aria-valuenow={percent}><i style:transform="scaleX({presetDownload.progress})"></i></span>
          <button type="button" class="btn-ghost btn-compact" aria-label="Stop the download" onclick={() => page.stopOffline()}>Stop</button>
        {:else}
          <span class="side">
            {#if presetDownload.failed}<span class="idle bad">Download failed</span>{:else if trouble}<span class="idle bad" title={trouble.detail}>{trouble.text}</span>{/if}
            {#each roles as role (role.step)}{@render tag('local', role)}{/each}
            {#if page.localOn && !roles.length}<span class="idle">Offline backup</span>
            {:else if !page.localOn && page.downloadMb && !presetDownload.failed}<span class="idle">Works offline<span class="size">, {formatModelSize(page.downloadMb)}</span></span>{/if}
          </span>
          {#if page.localOn || !page.downloadMb}
            {#if !page.localLeads}<Toggle checked={page.localOn} label="Use this computer as a backup" onchange={(on) => page.setOffline(on)} />{/if}
          {:else}
            <button type="button" class="btn-ghost btn-compact" disabled={!appStore.isOnline} aria-label="Download models for this computer" onclick={() => page.startOffline()}>{presetDownload.failed ? 'Try again' : 'Download'}</button>
          {/if}
        {/if}
      </div>
    </div>
  {/if}

  <div class="advanced" data-setting-target="advanced-models">
    <div class="fold">
      <button type="button" class="fold-button" bind:this={foldButton} aria-expanded={page.advanced} aria-controls={page.advanced ? 'models-advanced' : undefined} onclick={() => void page.setAdvanced(!page.advanced)}>Advanced options<span class="ui-chevron" class:open={page.advanced}><Icon name="chevronDown" size={14} /></span></button>
      {#if page.touched}<button type="button" class="btn-quiet btn-compact" onclick={backToAutomatic}>Back to automatic</button>{/if}
    </div>
    {#if page.advanced}
      <!-- It is open from the start for someone who left it open. -->
      <div id="models-advanced" class="inner" transition:unfold={{ duration: page.hydrated ? undefined : 0 }}>
        <div class="ui-card">
          {#each STEPS as step (step)}<ModelMenu {page} {step} />{/each}
          <div class="pick-row" data-setting-target="models-prompt">
            <span class="name">Cleanup prompt</span>
            <span class="side">{#if cleanupPromptStore.override}<span class="idle">Changed</span>{/if}<button type="button" class="btn-ghost btn-compact" aria-label="Edit cleanup prompt" onclick={editPrompt}>Edit</button></span>
          </div>
          <div class="pick-row" data-setting-target="models-strategy">
            <span class="name">Compare two speech models</span>
            <Toggle checked={page.choice.dualTranscription} disabled={!page.canCompare} label="Compare two speech models" onchange={(on) => page.setCompare(on)} />
          </div>
          {#if page.canRace || page.fastest}
            <div class="pick-row" data-setting-target="models-automatic">
              <span class="name">Use the fastest provider</span>
              <Toggle checked={page.fastest} label="Use the fastest provider" onchange={(on) => page.setFastest(on)} />
            </div>
          {/if}
        </div>
        {#if page.localOn || localFiles}
          <div class="ui-card">
            {@render offlineModel('transcription')}
            {@render offlineModel('cleanup')}
            <div class="pick-row" data-setting-target="models-memory">
              <span class="name">Free up memory</span>
              <div class="select"><CompactSelect value={page.memoryPolicy} options={MEMORY} label="Free up memory" menuId="models-local-memory-policy-menu" width={300} onchange={(policy) => void page.setMemoryPolicy(policy)} /></div>
            </div>
            {#if page.localModel('transcription')?.startsWith('local/')}
              <div class="pick-row">
                <span class="name">Speed on this computer</span>
                <span class="side"><span class="idle" role="status">{page.speed.text}</span><button type="button" class="btn-ghost btn-compact" aria-label="Test speed on this computer" disabled={page.speed.running} onclick={() => void page.testSpeed()}>{page.speed.running ? 'Testing…' : 'Test'}</button></span>
              </div>
            {/if}
            <div class="pick-row" data-setting-target="models-folder">
              <span class="name">Downloaded models</span>
              <button type="button" class="btn-ghost btn-compact" aria-label="Manage downloaded models" onclick={() => (dialog = { kind: 'files' })}>Manage</button>
            </div>
          </div>
        {/if}
      </div>
    {:else}
      <!-- tests/smoke counts the two models before anything is opened. -->
      <div hidden>{#each STEPS as step (step)}<ModelMenu {page} {step} />{/each}</div>
    {/if}
  </div>
</div>

{#if page.notice}
  {@const notice = page.notice}
  {@const use = notice.use}
  {#key notice}
    <Notice text={notice.text} error={notice.error} action={use && { label: 'Use it now', onclick: () => { dialog = null; page.useModel(use.step, use.id); } }} onundo={notice.undo ? () => page.undo() : undefined} onclose={() => page.say(null)} />
  {/key}
{/if}

{#if dialog?.kind === 'provider'}
  {@const id = dialog.id}
  <ProviderDialog {page} {id} restoreFocus={backTo(id)} onclose={() => (dialog = null)} onkey={() => { if (isBuiltin(id)) openKey(id, page.connected.includes(id)); }} onedit={() => fix(id)} onremove={() => (dialog = { kind: 'remove', id })} />
{:else if dialog?.kind === 'key'}
  {@const { id, replace } = dialog}
  <AddProviderDialog
    connected={page.connected}
    want={id}
    {replace}
    allowCustom={customProviderStore.providers.length < MOST_OWN}
    restoreFocus={backTo(id)}
    onclose={() => (dialog = null)}
    onconnected={(added, notice, isNew) => { dialog = null; page.providerAdded(added, notice, isNew); }}
    onmore={() => { dialog = editing = null; services?.openPicker(); }}
    onown={() => { dialog = editing = null; services?.openOwn(); }}
  />
{:else if dialog?.kind === 'remove'}
  {@const id = dialog.id}
  <ConfirmDialog
    title="Remove {providerDisplayLabel(id)}?"
    body={isBuiltin(id) ? 'This deletes its key from Verenu. You need a new key to connect it again.' : 'This deletes its address, models and key from Verenu.'}
    confirmLabel="Remove"
    danger
    restoreFocus={backTo(id)}
    oncancel={() => (dialog = { kind: 'provider', id })}
    onconfirm={() => void remove(id)}
  />
{:else if dialog?.kind === 'files'}
  <DownloadedModels {page} onclose={() => (dialog = null)} />
{/if}

<AddServiceDialog
  bind:this={services}
  builtins={[]}
  listed={[]}
  keyStatus={page.keys as Record<string, boolean>}
  connectBuiltin={() => () => {}}
  restoreFocus={() => rowOf(editing)}
  onchange={() => page.load({ own: true })}
  onsaved={(id, notice) => page.providerAdded(id as ProviderId, notice, editing === null)}
/>

<style>
  .top { display: flex; align-items: flex-start; justify-content: space-between; gap: 12px; }
  .offline { display: flex; align-items: center; gap: 7px; min-height: 29px; color: var(--danger); font-size: 13px; font-weight: 500; }
  .conflict { margin-bottom: 16px; }
  .models-body { transition: opacity var(--ui-duration-base) var(--ui-ease-out); }
  .models-body.stale { opacity: var(--ui-disabled-opacity); }
  .models-body.hydrating { opacity: 0; }
  .ui-card + .ui-card { margin-top: 16px; }

  .name { min-width: 0; color: var(--ink); font-size: 14px; font-weight: 500; }
  .start { margin: 0 0 12px; color: var(--ink-mute); font-size: 13px; }
  .line-card { display: flex; align-items: center; justify-content: space-between; gap: 16px; min-height: 56px; padding: 9px 16px; }

  .provider { position: relative; box-sizing: border-box; display: flex; align-items: center; gap: 12px; width: 100%; min-height: 56px; padding: 8px 16px; border: 0; background: none; color: inherit; font: inherit; text-align: left; }
  .provider + .provider { border-top: 1px solid var(--line-soft); }
  .provider > .name { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .provider > :global(*) { position: relative; }
  .provider > :not(.hit) { pointer-events: none; }
  .provider :is(.side button, .btn-ghost, .btn-primary), .provider > :global(.toggle) { pointer-events: auto; }
  .logo { flex: none; transition: opacity var(--ui-duration-base) var(--ui-ease-out); }
  .provider > .name { transition: opacity var(--ui-duration-base) var(--ui-ease-out); }
  .provider.out > :is(.logo, .name) { opacity: 0.45; }
  .plus { display: grid; place-items: center; width: 28px; height: 28px; color: var(--ink-mute); }
  .hit { position: absolute !important; inset: 0; border: 0; background: none; cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  .add { cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  .add > .name { color: var(--ink-soft); }
  .hit:hover, .add:hover { background: var(--control-hover); }
  .hit:focus-visible, .add:focus-visible { outline: 2px solid var(--focus); outline-offset: -3px; }
  .provider:first-child, .provider:first-child > .hit { border-radius: calc(var(--r-md) - 1px) calc(var(--r-md) - 1px) 0 0; }
  .provider:last-child { border-radius: 0 0 calc(var(--r-md) - 1px) calc(var(--r-md) - 1px); }
  .provider:only-child { border-radius: calc(var(--r-md) - 1px); }
  .side { display: flex; flex: 0 0 auto; align-items: center; justify-content: flex-end; gap: 6px; min-width: 0; }
  .role { z-index: 2; display: inline-flex; align-items: center; gap: 6px; min-height: 28px; box-sizing: border-box; padding: 3px 10px; border-radius: var(--r-sm); background: var(--paper-3); color: var(--ink-strong); font-size: var(--fs-small); font-weight: 500; white-space: nowrap; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  .provider:has(> .hit:hover) .role { background: var(--control-active); }
  .role em { max-width: 300px; overflow: hidden; color: var(--ink-mute); font-style: normal; font-weight: 400; text-overflow: ellipsis; }
  .idle { padding-right: 2px; color: var(--ink-faint); font-size: var(--fs-small); font-variant-numeric: tabular-nums; }
  .idle.bad { color: var(--danger); font-weight: 500; }
  .more { display: grid; color: var(--ink-faint); }
  .bar { position: relative; flex: none; overflow: hidden; width: 90px; height: 4px; border-radius: 4px; background: var(--paper-3); }
  .bar i { position: absolute; inset: 0; background: var(--voice); transform-origin: left; transition: transform 120ms linear; }

  .advanced { margin-top: 18px; }
  .fold { display: flex; align-items: center; gap: 12px; min-height: 30px; }
  .fold-button { display: inline-flex; align-items: center; gap: 6px; margin-left: -6px; padding: 6px; border: 0; border-radius: 6px; background: none; color: var(--ink-mute); font: inherit; font-size: 13px; font-weight: 500; white-space: nowrap; cursor: pointer; transition: color var(--ui-duration-fast) var(--ui-ease-out); }
  .fold-button:hover { color: var(--ink); }
  .fold-button:focus-visible { outline: 2px solid var(--focus); outline-offset: 0; }
  .fold-button .ui-chevron { display: grid; }
  .inner { padding-top: 8px; }

  .advanced :global(.pick-row) { position: relative; box-sizing: border-box; display: flex; align-items: center; justify-content: space-between; gap: 16px; min-height: 56px; padding: 9px 16px; }
  .advanced :global(.pick-row + .pick-row) { border-top: 1px solid var(--line-soft); }
  .advanced :global(.pick-row .name) { color: var(--ink); font-size: 13.5px; font-weight: 400; }
  .advanced :global(.pick-row :is(.select, .picker)) { flex: none; width: 300px; }
  .select[inert] { opacity: var(--ui-disabled-opacity); }

  @container settings-panel (max-width: 600px) {
    .role em { display: none; }
    .advanced :global(.pick-row:has(> :is(.select, .picker))) { flex-direction: column; align-items: stretch; gap: 6px; }
    .advanced :global(.pick-row :is(.select, .picker)) { width: 100%; }
    .select :global(.ui-dropdown-trigger) { width: 100% !important; }
    .line-card :global(.segmented-option) { padding-inline: 6px; }
  }
  @container settings-panel (max-width: 440px) {
    .provider { gap: 10px; padding-inline: 12px; }
    .line-card { flex-direction: column; align-items: stretch; gap: 8px; padding-inline: 12px; }
    .fold { flex-wrap: wrap; justify-content: space-between; gap: 0 4px; }
    .size { display: none; }
  }
</style>
