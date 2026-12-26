<script lang="ts">
  import { slide } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import { onDestroy, untrack } from 'svelte';
  import type { Context } from '../../stores';
  import { appLabel, contextsStore, saveContextChanges, saveEverywhereStyle, type ContextPatch } from '../../contextsStore.svelte';
  import { everywhereStyle, groupStyle, readsInstructions } from '../../contextStyle';
  import { CLEANUP_LEVELS, cleanupName, TONES, toneName } from '../../styleExamples';
  import { normalizeExe, type AppMapping } from '../../appMappings';
  import { classifyIpcError } from '../../errors';
  import { MOTION_MS, motionMs } from '../../motion';
  import { isAndroid, isMobile } from '../../platform';
  import { isT3App } from '../../t3Skills';
  import CompactSelect from '../../components/CompactSelect.svelte';
  import Icon from '../../components/Icon.svelte';
  import Toggle from '../../components/Toggle.svelte';

  let { context, mappings = [], onerror }: {
    context: Context;
    /** Older per-app settings, which still sit between a group and Everywhere. */
    mappings?: AppMapping[];
    onerror: (message: string) => void;
  } = $props();

  const INSTRUCTIONS_LIMIT = 300;

  const solo = $derived(context.is_everywhere);
  const everywhere = $derived(contextsStore.contexts.find((item) => item.is_everywhere) ?? null);
  const base = $derived(everywhereStyle(everywhere, contextsStore.defaults));
  const here = $derived(solo ? { ...base, own: { cleanup: null, tone: null, formatting: null } } : groupStyle(context, base));
  const ownInstructions = $derived(context.custom_instructions?.trim() ?? '');
  const reads = $derived(readsInstructions(here.cleanup));
  const unusedNote = $derived(reads ? '' : here.cleanup === 'none' ? 'Not used while cleanup is off' : 'Not used by Basic cleanup');

  /** "Default" follows Everywhere, so its line in the menu says what that is right now. */
  const withDefault = (now: string, options: { value: string; label: string; description?: string }[]) =>
    solo ? options : [{ value: '', label: 'Default', description: `${now}, from Everywhere` }, ...options];
  const cleanupOptions = $derived(withDefault(cleanupName(base.cleanup), [
    ...CLEANUP_LEVELS.map((level) => ({ value: level.id as string, label: level.name, description: level.desc })),
    // The older level stays listed only while it is in use.
    ...((solo ? here.cleanup : here.own.cleanup) === 'rules' ? [{ value: 'rules', label: cleanupName('rules') }] : []),
  ]));
  const toneOptions = $derived(withDefault(toneName(base.tone), TONES.map((tone) => ({ value: tone.id as string, label: tone.name, description: tone.desc }))));

  async function run(work: Promise<unknown>) {
    try { await work; } catch (error) { onerror(classifyIpcError(error).message); }
  }
  const save = (patch: ContextPatch) => run(saveContextChanges(context.id, patch));

  function pickCleanup(id: string) {
    if (id === 'rules') return;
    void (solo ? run(saveEverywhereStyle({ cleanup: id })) : save({ cleanup_intensity: id || null }));
  }
  function pickTone(id: string) {
    void (solo ? run(saveEverywhereStyle({ tone: id })) : save({ tone: id || null }));
  }

  let more = $state(false);
  let draft = $state(untrack(() => context.custom_instructions?.trim() ?? ''));
  function flushInstructions() {
    const next = draft.trim();
    if (next !== ownInstructions) void save({ custom_instructions: next || null });
  }
  onDestroy(flushInstructions);

  const formattingValue = $derived(here.own.formatting === null ? '' : here.own.formatting ? 'on' : 'off');
  const formattingOptions = $derived(withDefault(base.formatting ? 'On' : 'Off', [{ value: 'on', label: 'On' }, { value: 'off', label: 'Off' }]));

  const targets = $derived(contextsStore.targets.filter((target) => target.context_id === context.id));
  const hasT3 = $derived(!isAndroid && (solo || [...targets, ...contextsStore.subApps.filter((subApp) => subApp.context_id === context.id)].some((target) => isT3App(target.executable))));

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

<section class="writes" aria-label={solo ? 'How it writes' : 'How it writes here'}>
  <div class="line" data-part="cleanup">
    <span class="name">Cleanup</span>
    <CompactSelect value={solo ? here.cleanup : here.own.cleanup ?? ''} options={cleanupOptions} label="Cleanup" menuMinWidth={250} onchange={pickCleanup} />
  </div>
  <div class="line" data-part="tone">
    <span class="name">Tone{#if unusedNote}<small>{unusedNote}</small>{/if}</span>
    <CompactSelect value={solo ? here.tone : here.own.tone ?? ''} options={toneOptions} label="Tone" menuMinWidth={250} onchange={pickTone} />
  </div>
  <button type="button" class="line more-toggle" aria-expanded={more} aria-controls={more ? 'context-more' : undefined} onclick={() => { more = !more; }}>
    <span class="name">More</span>
    {#if ownInstructions && !more}<span class="more-hint" title={ownInstructions}>{ownInstructions}</span>{/if}
    <Icon name="chevronDown" size={15} />
  </button>
  {#if more}
    <div id="context-more" transition:slide={{ duration: motionMs(MOTION_MS.base), easing: cubicOut }}>
      <div class="instructions" data-part="instructions">
        <label class="name" for="context-custom-instructions">Instructions{#if unusedNote}<small>{unusedNote}</small>{/if}</label>
        <textarea id="context-custom-instructions" class="ui-input scrollbar-standard" placeholder="Always write dates as DD/MM/YYYY." bind:value={draft} maxlength={INSTRUCTIONS_LIMIT} rows="2" spellcheck="false" dir="auto" onblur={flushInstructions}></textarea>
        {#if draft.length >= INSTRUCTIONS_LIMIT}<span class="count" role="status">{INSTRUCTIONS_LIMIT} characters is the limit</span>{/if}
      </div>
      <div class="line" data-part="formatting">
        <span class="name">Match surrounding capitals and spaces</span>
        {#if solo}<Toggle checked={here.formatting} label="Smart formatting" onchange={(on) => void run(saveEverywhereStyle({ formatting: on }))} />
        {:else}<CompactSelect value={formattingValue} options={formattingOptions} label="Smart formatting" onchange={(value) => void save({ contextual_formatting_override: value === '' ? null : value === 'off' })} />{/if}
      </div>
      {#if !isMobile}
        <div class="line" data-part="chunks">
          <span class="name">Paste long text in chunks</span>
          <Toggle checked={context.paste_in_chunks} label="Paste in chunks" onchange={(value) => void save({ paste_in_chunks: value })} />
        </div>
      {/if}
      {#if hasT3}
        <div class="line" data-part="t3">
          <span class="name">T3 Code skill names</span>
          <Toggle checked={!context.t3_skill_mentions_disabled} label="Format spoken skill names in T3 Code" onchange={(value) => void save({ t3_skill_mentions_disabled: !value })} />
        </div>
      {/if}
    </div>
  {/if}

  {#if here.cleanup === 'rules'}
    <p class="note" role="note"><Icon name="info" size={14} />Basic is an older level that ignores tone and instructions. Once you pick another, it is gone.</p>
  {/if}
  {#each mappingNotes as text (text)}<p class="note"><Icon name="info" size={14} />{text}</p>{/each}
</section>

<style>
  .line { position: relative; display: flex; align-items: center; justify-content: space-between; gap: var(--s-4); width: 100%; min-height: 52px; }
  .line::before { content: ''; position: absolute; top: 0; left: 0; right: 0; height: 1px; background: var(--line-soft); }
  .writes > .line:first-child::before { display: none; }
  .name { flex: 0 1 auto; min-width: 0; color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; line-height: 1.4; }
  .name small { display: block; color: var(--ink-mute); font-size: var(--fs-small); font-weight: 400; }

  .more-toggle { margin: 0; padding: 0; border: 0; background: transparent; color: var(--ink-faint); font: inherit; text-align: left; cursor: pointer; }
  .more-toggle :global(svg) { flex: 0 0 auto; margin-right: 10px; transition: transform var(--ui-duration-fast) var(--ui-ease-out); }
  .more-toggle[aria-expanded='true'] :global(svg) { transform: rotate(180deg); }
  .more-toggle:focus-visible { border-radius: var(--r-xs); outline: 2px solid var(--focus); outline-offset: 2px; }
  .more-hint { flex: 1 1 auto; min-width: 0; overflow: hidden; color: var(--ink-mute); font-size: var(--fs-body); text-align: right; text-overflow: ellipsis; white-space: nowrap; }

  .instructions { display: grid; gap: var(--s-2); padding: var(--s-1) 0 var(--s-4); }
  .instructions textarea { display: block; box-sizing: border-box; width: 100%; min-height: 60px; line-height: 1.5; resize: vertical; }
  .count { color: var(--ink-mute); font-size: var(--fs-small); }

  .note { display: flex; align-items: flex-start; gap: 7px; margin: var(--s-2) 0 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; }
  .note :global(svg) { flex: 0 0 auto; margin-top: 2px; }
</style>
