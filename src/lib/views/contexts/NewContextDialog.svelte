<script lang="ts">
  import { tick } from 'svelte';
  import { fade } from 'svelte/transition';
  import { appLabel, assignApp, assignSubApp, assignWebsite, contextsStore, loadContexts, selectContext } from '../../contextsStore.svelte';
  import { CONTEXT_TEMPLATES, freeContextName, templateApps, type ContextTemplate } from '../../contextTemplates';
  import { cleanupName, toneName } from '../../styleExamples';
  import { normalizeExe } from '../../appMappings';
  import { classifyIpcError } from '../../errors';
  import { invoke } from '../../tauri';
  import type { Context } from '../../stores';
  import { MOTION_MS, motionMs } from '../../motion';
  import { phone } from '../../phone/phone.svelte';
  import AppIcon from '../../components/AppIcon.svelte';
  import Dialog from '../../components/Dialog.svelte';
  import Icon from '../../components/Icon.svelte';
  import SiteIcon from '../../components/SiteIcon.svelte';
  import SubAppIcon from '../../components/SubAppIcon.svelte';
  import TargetChip from './TargetChip.svelte';
  import TargetPicker, { appKey, siteKey, type TargetPick } from './TargetPicker.svelte';

  let { onclose, onerror }: { onclose: () => void; onerror: (message: string) => void } = $props();

  const NAME_LIMIT = 30;
  let template = $state<ContextTemplate | null>(null);
  let picks = $state<TargetPick[]>([]);
  let typedName = $state<string | null>(null);
  let nameInput = $state<HTMLInputElement | null>(null);
  let error = $state('');
  let busy = $state(false);

  const names = $derived(contextsStore.contexts.map((context) => context.name));
  const suggestedName = $derived(template || picks[0] ? freeContextName(template?.name ?? picks[0].label, names, NAME_LIMIT) : '');
  const name = $derived(typedName ?? suggestedName);
  const picked = $derived(new Set(picks.map((pick) => pick.key)));
  const ownerOf = (pick: TargetPick) => {
    const id = pick.kind === 'app' ? contextsStore.targets.find((target) => normalizeExe(target.executable) === normalizeExe(pick.app.exe))?.context_id
      : pick.kind === 'website' ? contextsStore.websites.find((site) => site.domain === pick.domain)?.context_id : pick.subApp.context_id;
    return contextsStore.contexts.find((context) => context.id === id)?.name ?? null;
  };
  const moving = $derived(picks.map((pick) => ({ label: pick.label, owner: ownerOf(pick) })).filter((item) => item.owner));

  /** Apps a template added, so switching templates swaps those and keeps what the person picked. */
  let fromTemplate = new Set<string>();

  function useTemplate(next: ContextTemplate) {
    const kept = picks.filter((pick) => !fromTemplate.has(pick.key));
    fromTemplate = new Set();
    template = template?.id === next.id ? null : next;
    const owned = new Set(contextsStore.targets.map((target) => normalizeExe(target.executable)));
    const added: TargetPick[] = template
      ? templateApps(template, contextsStore.installedApps).filter((app) => !owned.has(normalizeExe(app.exe)) && !kept.some((pick) => pick.key === appKey(app.exe)))
        .map((app) => ({ kind: 'app', key: appKey(app.exe), label: app.name, app }))
      : [];
    for (const pick of added) fromTemplate.add(pick.key);
    picks = [...kept, ...added];
  }

  function remove(key: string) {
    fromTemplate.delete(key);
    picks = picks.filter((pick) => pick.key !== key);
  }

  async function create() {
    // Enter in either field can arrive again while the group is being made.
    if (busy) return;
    const finalName = name.trim();
    if (!finalName) { error = 'Give this group a name.'; nameInput?.focus(); return; }
    busy = true;
    error = '';
    let created: Context | null = null;
    try {
      created = await invoke<Context>('create_context', {
        name: finalName,
        icon: template?.icon ?? null,
        tone: template?.tone ?? null,
        cleanupIntensity: template?.cleanup ?? null,
        customInstructions: template?.instructions ?? null,
        contextualFormattingOverride: null,
      });
      contextsStore.contexts = [...contextsStore.contexts, created];
      for (const pick of picks) {
        if (pick.kind === 'app') await assignApp(created.id, pick.app);
        else if (pick.kind === 'website') await assignWebsite(created.id, pick.domain);
        else await assignSubApp(pick.subApp, created.id);
      }
    } catch (reason) {
      const { kind, message } = classifyIpcError(reason);
      if (!created) {
        error = kind === 'duplicate' ? `You already have a group called ${finalName}.` : message;
        busy = false;
        await tick();
        nameInput?.focus();
        return;
      }
      onerror(message);
    }
    await loadContexts(true);
    selectContext(created.id);
    window.dispatchEvent(new Event('verenu:context-saved'));
    onclose();
  }
</script>

<Dialog title={phone.on ? 'New group' : 'New context group'} width={560} {busy} class="modal-card context-modal" initialFocus={() => nameInput} {onclose}>
  <div class="part">
    <label class="part-title" for="context-name">Name</label>
    <input id="context-name" class="ui-input" bind:this={nameInput} value={name} oninput={(event) => { typedName = event.currentTarget.value; error = ''; }} aria-label="Context group name" maxlength={NAME_LIMIT} placeholder="Work email" autocomplete="off" aria-invalid={Boolean(error)} aria-describedby={error ? 'context-name-error' : undefined} onkeydown={(event) => { if (event.key === 'Enter') void create(); }} />
    {#if error}<p id="context-name-error" class="save-error" role="alert">{error}</p>
    {:else if name.length >= NAME_LIMIT}<p class="hint" role="status">{NAME_LIMIT} characters is the limit</p>{/if}
  </div>

  <div class="part">
    <div class="part-title">Start from</div>
    <div class="templates" role="group" aria-label="Start from a template">
      {#each CONTEXT_TEMPLATES as item (item.id)}
        <button type="button" class="template" class:is-selected={template?.id === item.id} aria-pressed={template?.id === item.id} onclick={() => useTemplate(item)}>
          <Icon name={item.icon} size={16} /><span class="template-name">{item.name}</span>
          <span class="template-desc">{toneName(item.tone)} tone, {cleanupName(item.cleanup).toLowerCase()} cleanup</span>
        </button>
      {/each}
    </div>
    {#if template}
      <div class="hint" in:fade={{ duration: motionMs(MOTION_MS.fast) }}>With these instructions, which you can change later:
        <ul>{#each template.instructions.split('\n') as rule (rule)}<li>{rule}</li>{/each}</ul>
      </div>
    {/if}
  </div>

  <div class="part">
    <div class="part-title">Use it in</div>
    <TargetPicker folded={!template?.sites?.length} {picked} suggestedSites={template?.sites ?? []} suggestedLabel={template ? `Websites for ${template.name.toLowerCase()}` : ''}
      onpick={(pick) => { picks = [...picks, pick]; }} onenter={() => void create()} />
    {#if picks.length > 0}
      <div class="chips">
        {#each picks as pick (pick.key)}
          <TargetChip label={pick.label} onremove={() => remove(pick.key)}>
            {#if pick.kind === 'app'}<AppIcon exe={pick.app.exe} label={pick.label} size={16} />
            {:else if pick.kind === 'website'}<SiteIcon domain={pick.domain} size={16} />
            {:else}<SubAppIcon subApp={pick.subApp} label={appLabel(pick.subApp.executable, pick.subApp.app_name)} />{/if}
          </TargetChip>
        {/each}
      </div>
    {/if}
    {#each moving as item (item.label)}<p class="hint">{item.label} moves here from {item.owner}.</p>{/each}
  </div>

  {#snippet footer()}
    {#if !phone.on}<button type="button" class="btn-ghost" disabled={busy} onclick={onclose}>Cancel</button>{/if}
    <button type="button" class="btn-primary" disabled={busy} onclick={() => void create()}>{busy ? 'Creating…' : phone.on ? 'Create group' : 'Create context group'}</button>
  {/snippet}
</Dialog>

<style>
  .part + .part { margin-top: var(--s-5); }
  .part-title { display: block; margin-bottom: 6px; color: var(--ink-strong); font-size: var(--fs-small); font-weight: 500; }
  .templates { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: var(--s-2); }
  .template { display: grid; grid-template-columns: auto minmax(0, 1fr); align-items: center; gap: 4px 7px; padding: 10px; border: 1px solid var(--line-strong); border-radius: var(--r-sm); background: var(--card); color: var(--ink-soft); font: inherit; text-align: left; cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out), border-color var(--ui-duration-fast) var(--ui-ease-out); }
  .template:hover { background: var(--control-hover); }
  .template.is-selected { border-color: var(--ink); background: var(--paper-2); box-shadow: inset 0 0 0 1px var(--ink); }
  .template:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .template-name { color: var(--ink-strong); font-size: var(--fs-body); font-weight: 600; }
  .template-desc { grid-column: 1 / -1; color: var(--ink-mute); font-size: var(--fs-caption); line-height: 1.4; }
  #context-name { width: 100%; }
  .hint { margin: 6px 0 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.5; overflow-wrap: anywhere; text-wrap: pretty; }
  .hint ul { margin: 2px 0 0; padding-left: 18px; }
  .chips { display: flex; flex-wrap: wrap; gap: 6px; margin-top: var(--s-2); }
  .save-error { margin: 6px 0 0; color: var(--danger); font-size: var(--fs-small); line-height: 1.5; }
  @media (max-width: 560px) { .templates { grid-template-columns: repeat(2, minmax(0, 1fr)); } }
</style>
