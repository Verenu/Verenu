<script lang="ts">
  import { slide } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import { onDestroy, tick, untrack } from 'svelte';
  import { appStore, type Context } from '../../stores';
  import { appLabel, contextsStore, saveContextChanges, saveEverywhereStyle, type ContextPatch } from '../../contextsStore.svelte';
  import { everywhereStyle, groupStyle, readsInstructions } from '../../contextStyle';
  import { CLEANUP_LEVELS, cleanupName, TONES, toneName, writtenExample } from '../../styleExamples';
  import { normalizeExe, type AppMapping } from '../../appMappings';
  import { classifyIpcError } from '../../errors';
  import { MOTION_MS, motionMs } from '../../motion';
  import { isAndroid, isMobile } from '../../platform';
  import { isT3App } from '../../t3Skills';
  import CompactSelect from '../../components/CompactSelect.svelte';
  import ContextIcon from '../../components/ContextIcon.svelte';
  import Disclosure from '../../components/Disclosure.svelte';
  import Icon from '../../components/Icon.svelte';
  import InfoTip from '../../components/InfoTip.svelte';
  import Row from '../../components/Row.svelte';
  import Toggle from '../../components/Toggle.svelte';
  import StyleChoices from './StyleChoices.svelte';

  let { context, mappings = [], onerror }: {
    context: Context;
    /** Older per-app settings, which still sit between a group and Everywhere. */
    mappings?: AppMapping[];
    onerror: (message: string) => void;
  } = $props();

  const INSTRUCTIONS_LIMIT = 300;
  type Part = 'cleanup' | 'tone' | 'instructions';

  const solo = $derived(context.is_everywhere);
  const everywhere = $derived(contextsStore.contexts.find((item) => item.is_everywhere) ?? null);
  const base = $derived(everywhereStyle(everywhere, contextsStore.defaults));
  const here = $derived(solo ? { ...base, own: { cleanup: null, tone: null, formatting: null } } : groupStyle(context, base));
  const baseExample = $derived(writtenExample(base.cleanup, base.tone));
  const hereExample = $derived(writtenExample(here.cleanup, here.tone));
  const everywhereInstructions = $derived(everywhere?.custom_instructions?.trim() ?? '');
  const ownInstructions = $derived(context.custom_instructions?.trim() ?? '');
  const reads = $derived(readsInstructions(here.cleanup));
  const unusedNote = $derived(reads ? '' : here.cleanup === 'none' ? 'Not used while cleanup is off' : 'Not used by Basic cleanup');

  let open = $state<Part | null>(null);
  let root = $state<HTMLElement | null>(null);
  let instructionsEl = $state<HTMLTextAreaElement | null>(null);

  const cleanupChoices = $derived(CLEANUP_LEVELS.map((level) => ({ ...level, sample: writtenExample(level.id, here.tone) })));
  const toneChoices = $derived(TONES.map((tone) => ({ ...tone, sample: writtenExample(reads ? here.cleanup : 'medium', tone.id) })));
  const inherit = (name: string, sample: string) => ({ id: '', name: 'Same as Everywhere', desc: name, sample });

  async function run(work: Promise<unknown>) {
    try { await work; } catch (error) { onerror(classifyIpcError(error).message); }
  }
  const save = (patch: ContextPatch) => run(saveContextChanges(context.id, patch));

  function pickCleanup(id: string) {
    void (solo ? run(saveEverywhereStyle({ cleanup: id })) : save({ cleanup_intensity: id || null }));
  }
  function pickTone(id: string) {
    void (solo ? run(saveEverywhereStyle({ tone: id })) : save({ tone: id || null }));
  }

  async function toggle(part: Part) {
    if (open === 'instructions') flushInstructions();
    open = open === part ? null : part;
    if (open !== 'instructions') return;
    draft = ownInstructions;
    await tick();
    instructionsEl?.focus({ preventScroll: true });
  }

  /** The button that was pressed goes away with the override, so keep the keyboard on the same row. */
  async function reset(part: Part, patch: ContextPatch) {
    if (part === 'instructions') { open = null; }
    await save(patch);
    await tick();
    root?.querySelector<HTMLElement>(`[data-part="${part}"] .value-button`)?.focus({ preventScroll: true });
  }

  let draft = $state('');
  function flushInstructions() {
    const next = draft.trim();
    if (next !== ownInstructions) void save({ custom_instructions: next || null });
  }
  onDestroy(() => { if (open === 'instructions') flushInstructions(); });

  const formattingValue = $derived(here.own.formatting === null ? 'inherit' : here.own.formatting ? 'on' : 'off');
  const formattingOptions = $derived([
    { value: 'inherit', label: 'Same as Everywhere', description: base.formatting ? 'On' : 'Off' },
    { value: 'on', label: 'On' },
    { value: 'off', label: 'Off' },
  ]);

  const targets = $derived(contextsStore.targets.filter((target) => target.context_id === context.id));
  const hasT3 = $derived(!isAndroid && (solo || [...targets, ...contextsStore.subApps.filter((subApp) => subApp.context_id === context.id)].some((target) => isT3App(target.executable))));
  /** One extra setting is shown as it is. Only two or more are worth folding away. */
  const extras = $derived(Number(!isMobile) + Number(hasT3));
  let advancedOpen = $state(untrack(() => context.paste_in_chunks || Boolean(context.t3_skill_mentions_disabled)));

  const mappingNotes = $derived.by(() => {
    if (solo) return [];
    return targets.flatMap((target) => {
      const mapping = mappings.find((item) => normalizeExe(item.exe) === normalizeExe(target.executable));
      if (!mapping) return [];
      const kept = [
        !here.own.cleanup && mapping.cleanup_intensity?.trim() ? `${cleanupName(mapping.cleanup_intensity)} cleanup` : '',
        !here.own.tone && mapping.profile?.trim() ? `${toneName(mapping.profile)} tone` : '',
      ].filter(Boolean);
      return kept.length ? [`${appLabel(target.executable, target.app_name)} keeps ${kept.join(' and ')} from an older app setting. Choose a value here to replace it.`] : [];
    });
  });
</script>

{#snippet valueButton(part: Part, name: string, value: string, own: boolean)}
  <button type="button" class="ui-dropdown-trigger ui-dropdown-trigger--compact value-button" class:own aria-expanded={open === part} aria-controls={open === part ? `context-${part}` : undefined} aria-label={`${name}: ${value}`} onclick={() => void toggle(part)}>
    <span>{value}</span><Icon name="chevronDown" size={13} />
  </button>
{/snippet}

{#snippet resetButton(part: Part, patch: ContextPatch)}
  <button type="button" class="btn-quiet btn-compact reset" onclick={() => void reset(part, patch)}><Icon name="undo" size={13} />Use Everywhere</button>
{/snippet}

{#snippet extraRows()}
  {#if !isMobile}
    <Row label="Paste in chunks" description={solo ? 'Pastes long text in small pieces. Used only where no group applies.' : 'Pastes long text in small pieces, for command line tools that drop a big paste.'}>
      <Toggle checked={context.paste_in_chunks} label="Paste in chunks" onchange={(value) => void save({ paste_in_chunks: value })} />
    </Row>
  {/if}
  {#if hasT3}
    <Row label="T3 Code skill names" description="Turns a spoken skill name into the /command T3 Code expects.">
      <Toggle checked={!context.t3_skill_mentions_disabled} label="Format spoken skill names in T3 Code" onchange={(value) => void save({ t3_skill_mentions_disabled: !value })} />
    </Row>
  {/if}
{/snippet}

<section bind:this={root} class="ui-group changes" aria-labelledby="context-changes-title">
  <div class="ui-group-head">
    <h3 id="context-changes-title" class="ui-group-title">{solo ? 'How it writes' : 'What this group changes'}</h3>
    {#if solo}<button type="button" class="ui-link head-link" onclick={() => { appStore.currentPage = 'style'; }}>Compare on the Style page</button>{/if}
  </div>

  <div class="ui-card table" class:solo>
    {#if !solo}
      <div class="line head" aria-hidden="true">
        <span></span>
        <span>Everywhere</span>
        <span class="head-name"><span class="head-icon" style:color={context.color ?? undefined}><ContextIcon icon={context.icon} size={14} /></span><span class="clip">{context.name}</span></span>
      </div>
    {/if}

    <div class="line example">
      <span class="name">Example</span>
      {#if !solo}<p class="from"><span class="from-label">Everywhere</span>{baseExample}</p>{/if}
      <p class="to">{#if hereExample === baseExample && !solo}<span class="same">Reads the same</span>{:else}{hereExample}{/if}</p>
    </div>

    <div class="line" data-part="cleanup">
      <span class="name">Cleanup</span>
      {#if !solo}<span class="from" class:replaced={here.own.cleanup}><span class="from-label">Everywhere</span>{cleanupName(base.cleanup)}</span>{/if}
      <div class="to">
        {@render valueButton('cleanup', 'Cleanup', solo || here.own.cleanup ? cleanupName(here.cleanup) : 'Same as Everywhere', solo || Boolean(here.own.cleanup))}
        {#if here.own.cleanup}{@render resetButton('cleanup', { cleanup_intensity: null })}{/if}
      </div>
    </div>
    {#if open === 'cleanup'}
      <div id="context-cleanup" class="editor" transition:slide={{ duration: motionMs(MOTION_MS.base), easing: cubicOut }}>
        <StyleChoices label="Cleanup" value={solo ? here.cleanup : here.own.cleanup ?? ''} onpick={pickCleanup}
          choices={solo ? cleanupChoices : [inherit(cleanupName(base.cleanup), writtenExample(base.cleanup, here.tone)), ...cleanupChoices]} />
      </div>
    {/if}

    <div class="line" data-part="tone">
      <span class="name">Tone{#if unusedNote}<span class="name-note">{unusedNote}</span>{/if}</span>
      {#if !solo}<span class="from" class:replaced={here.own.tone}><span class="from-label">Everywhere</span>{toneName(base.tone)}</span>{/if}
      <div class="to">
        {@render valueButton('tone', 'Tone', solo || here.own.tone ? toneName(here.tone) : 'Same as Everywhere', solo || Boolean(here.own.tone))}
        {#if here.own.tone}{@render resetButton('tone', { tone: null })}{/if}
      </div>
    </div>
    {#if open === 'tone'}
      <div id="context-tone" class="editor" transition:slide={{ duration: motionMs(MOTION_MS.base), easing: cubicOut }}>
        <StyleChoices label="Tone" value={solo ? here.tone : here.own.tone ?? ''} onpick={pickTone}
          choices={solo ? toneChoices : [inherit(toneName(base.tone), writtenExample(reads ? here.cleanup : 'medium', base.tone)), ...toneChoices]} />
      </div>
    {/if}

    <div class="line" data-part="instructions">
      <span class="name">
        <span class="name-tip">Instructions <InfoTip label="About instructions" text={solo ? 'Extra directions for AI cleanup, used for every dictation. Groups can add their own. Voice commands are separate, in Settings > Text.' : 'Extra directions for AI cleanup. The ones from Everywhere always apply, and these are added after them. Voice commands are separate, in Settings > Text.'} /></span>
        {#if unusedNote}<span class="name-note">{unusedNote}</span>{:else if !solo}<span class="name-note">Added on top of Everywhere</span>{/if}
      </span>
      {#if !solo}<span class="from" class:is-none={!everywhereInstructions}><span class="from-label">Everywhere</span><span class="clamp" title={everywhereInstructions}>{everywhereInstructions || 'None'}</span></span>{/if}
      <div class="to">
        {#if ownInstructions && open !== 'instructions'}<p class="clamp own-text" dir="auto" title={ownInstructions}>{ownInstructions}</p>{/if}
        <button type="button" class="btn-ghost btn-compact value-button" aria-expanded={open === 'instructions'} aria-label={ownInstructions ? 'Edit instructions' : 'Add instructions'} onclick={() => void toggle('instructions')}>{open === 'instructions' ? 'Done' : ownInstructions ? 'Edit' : 'Add'}</button>
      </div>
    </div>
    {#if open === 'instructions'}
      <div id="context-instructions" class="editor instructions" transition:slide={{ duration: motionMs(MOTION_MS.base), easing: cubicOut }}>
        <textarea id="context-custom-instructions" bind:this={instructionsEl} class="ui-input scrollbar-standard" aria-label="Custom instructions" placeholder="e.g. Always write dates as DD/MM/YYYY." bind:value={draft} maxlength={INSTRUCTIONS_LIMIT} rows="3" spellcheck="false" dir="auto" onblur={flushInstructions}
          onkeydown={(event) => { if (event.key === 'Escape') { event.stopPropagation(); void toggle('instructions'); } }}></textarea>
        <span class="count ui-num" class:is-limit={draft.length >= INSTRUCTIONS_LIMIT}>{draft.length}/{INSTRUCTIONS_LIMIT}</span>
      </div>
    {/if}

    <div class="line">
      <span class="name"><span class="name-tip">Smart formatting <InfoTip label="About smart formatting" text="Fits capital letters and spaces to the text already around your cursor." /></span></span>
      {#if !solo}<span class="from" class:replaced={here.own.formatting !== null}><span class="from-label">Everywhere</span>{base.formatting ? 'On' : 'Off'}</span>{/if}
      <div class="to">
        {#if solo}
          <Toggle checked={here.formatting} label="Smart formatting" onchange={(on) => void run(saveEverywhereStyle({ formatting: on }))} />
        {:else}
          <CompactSelect class={here.own.formatting === null ? 'inherited' : 'own'} value={formattingValue} options={formattingOptions} label="Smart formatting" openAbove
            onchange={(value) => void save({ contextual_formatting_override: value === 'inherit' ? null : value === 'off' })} />
          {#if here.own.formatting !== null}<button type="button" class="btn-quiet btn-compact reset" onclick={() => void save({ contextual_formatting_override: null })}><Icon name="undo" size={13} />Use Everywhere</button>{/if}
        {/if}
      </div>
    </div>

    {#if extras > 0}
      <div class="more" class:is-single={extras === 1}>
        {#if extras === 1}{@render extraRows()}
        {:else}<Disclosure id="context-advanced" label="More options" bind:open={advancedOpen}>{@render extraRows()}</Disclosure>{/if}
      </div>
    {/if}
  </div>

  {#if here.cleanup === 'rules'}
    <p class="note" role="note"><Icon name="info" size={14} />{here.own.cleanup || solo ? '' : 'Everywhere uses Basic. '}Basic cleanup runs on this device and ignores tone and instructions. They stay saved for AI cleanup. It cannot be chosen again once you pick another level.</p>
  {/if}
  {#each mappingNotes as text (text)}<p class="note"><Icon name="info" size={14} />{text}</p>{/each}
</section>

<style>
  .changes { container: context-changes / inline-size; }
  .head-link { color: var(--ink-mute); font-size: var(--fs-small); }

  .line { position: relative; display: grid; grid-template-columns: 156px minmax(0, 1fr) minmax(0, 1.25fr); align-items: center; gap: 4px var(--s-5); min-height: 52px; padding: 9px var(--s-4); }
  .solo .line { grid-template-columns: 156px minmax(0, 1fr); }
  .line + .line::before, .editor + .line::before { content: ''; position: absolute; top: 0; left: var(--s-4); right: 0; height: 1px; background: var(--line-soft); }

  .head { min-height: 36px; padding-block: 6px; color: var(--ink-mute); font-size: var(--fs-small); font-weight: 500; }
  .head-name { display: flex; align-items: center; gap: 7px; min-width: 0; color: var(--ink-strong); font-weight: 600; }
  .head-icon { display: inline-flex; flex: 0 0 auto; }
  .clip { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  .name { display: flex; flex-direction: column; align-items: flex-start; color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; line-height: 1.4; }
  .name-tip { display: inline-flex; align-items: center; gap: 6px; }
  .name-note { color: var(--ink-mute); font-size: var(--fs-caption); font-weight: 400; }

  .from { min-width: 0; margin: 0; color: var(--ink-soft); font-size: var(--fs-body); line-height: 1.5; overflow-wrap: anywhere; transition: color var(--ui-duration-fast) var(--ui-ease-out); }
  .from.replaced { color: var(--ink-mute); }
  .from-label { display: none; }
  .to { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 6px; min-width: 0; }

  .example { align-items: start; padding-block: 13px; }
  .example .from, .example .to { font-size: var(--fs-body); line-height: 1.5; text-wrap: pretty; }
  .example .from { color: var(--ink-mute); }
  .example .to { display: block; margin: 0; color: var(--ink-strong); overflow-wrap: anywhere; }
  .same { color: var(--ink-mute); }

  .value-button { max-width: 100%; }
  .value-button.ui-dropdown-trigger { gap: 6px; color: var(--ink-mute); font-weight: 400; }
  .value-button.own { color: var(--ink-strong); font-weight: 500; }
  .to :global(.compact-select .ui-dropdown-trigger) { color: var(--ink-strong); font-weight: 500; }
  .to :global(.compact-select.inherited .ui-dropdown-trigger) { color: var(--ink-mute); font-weight: 400; }
  .to :global(.compact-select-menu) { right: auto; left: 0; }
  .reset { gap: 5px; padding-inline: 7px; }

  .clamp { display: -webkit-box; overflow: hidden; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow-wrap: anywhere; }
  .own-text { flex: 1 1 160px; margin: 0; color: var(--ink-strong); font-size: var(--fs-body); line-height: 1.5; white-space: pre-line; }

  .editor { background: var(--paper-2); box-shadow: inset 0 1px 0 var(--line-soft), inset 0 -1px 0 var(--line-soft); }
  .editor :global(.style-card) { border-radius: 0; }
  .editor + .line::before { display: none; }
  .instructions { padding: var(--s-3) var(--s-4); }
  .instructions textarea { display: block; box-sizing: border-box; width: 100%; min-height: 84px; line-height: 1.5; resize: vertical; }
  .count { display: block; margin-top: 4px; color: var(--ink-mute); font-size: var(--fs-caption); text-align: right; }
  .count.is-limit { color: var(--danger); }

  .more { position: relative; padding: 6px var(--s-4); }
  .more.is-single { padding-block: 0; }
  .more::before { content: ''; position: absolute; top: 0; left: var(--s-4); right: 0; height: 1px; background: var(--line-soft); }
  .more :global(.disclosure-trigger) { color: var(--ink-mute); font-size: var(--fs-small); }
  .more :global(.ui-row) { padding-inline: 0; }
  .more :global(.ui-row::before) { left: 0; }

  .note { display: flex; align-items: flex-start; gap: 7px; margin: var(--s-2) 2px 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; }
  .note :global(svg) { flex: 0 0 auto; margin-top: 2px; }

  @container context-changes (max-width: 620px) {
    .head { display: none; }
    .head + .line::before { display: none; }
    .line, .solo .line { grid-template-columns: minmax(0, 1fr); gap: 4px; align-items: start; padding-block: 12px; }
    .solo .line:not(.example) { grid-template-columns: minmax(0, 1fr) auto; align-items: center; }
    .from { color: var(--ink-mute); font-size: var(--fs-small); }
    .from-label { display: inline; }
    .from-label::after { content: ': '; }
    .from:has(.clamp) { display: flex; gap: 4px; }
    .from.is-none:has(.clamp) { display: none; }
    .to { margin-top: 4px; }
    .example .from { font-size: var(--fs-small); }
  }
  :global(.app[data-android='true']) .value-button { min-height: 40px; }
</style>
