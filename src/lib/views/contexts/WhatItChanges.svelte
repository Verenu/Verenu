<script lang="ts">
  import { onDestroy, tick, untrack, type Snippet } from 'svelte';
  import type { Context } from '../../stores';
  import { openStylePage } from '../../navigation.svelte';
  import { appLabel, contextsStore, saveContextChanges, saveEverywhereStyle, type ContextPatch } from '../../contextsStore.svelte';
  import { everywhereStyle, groupStyle, readsInstructions } from '../../contextStyle';
  import { CLEANUP_LEVELS, cleanupName, TONES, toneName } from '../../styleExamples';
  import { normalizeExe, type AppMapping } from '../../appMappings';
  import { classifyIpcError } from '../../errors';
  import { unfold } from '../../motion';
  import { isAndroid, isMobile } from '../../platform';
  import { isT3App } from '../../t3Skills';
  import CompactSelect from '../../components/CompactSelect.svelte';
  import Icon from '../../components/Icon.svelte';
  import Toggle from '../../components/Toggle.svelte';
  import Dialog from '../../components/Dialog.svelte';
  import PhoneChoice from '../../phone/PhoneChoice.svelte';
  import { phone } from '../../phone/phone.svelte';

  let { context, mappings = [], onerror, children }: {
    context: Context;
    /** Older per-app settings, which still sit between a group and Everywhere. */
    mappings?: AppMapping[];
    onerror: (message: string) => void;
    /** On a phone, where the group is used sits between how it writes and its instructions. */
    children?: Snippet;
  } = $props();

  const INSTRUCTIONS_LIMIT = 300;

  const solo = $derived(context.is_everywhere);
  const everywhere = $derived(contextsStore.contexts.find((item) => item.is_everywhere) ?? null);
  const base = $derived(everywhereStyle(everywhere, contextsStore.defaults));
  const here = $derived(solo ? { ...base, own: { cleanup: null, tone: null, formatting: null, send: null } } : groupStyle(context, base));
  const ownInstructions = $derived(context.custom_instructions?.trim() ?? '');
  const reads = $derived(readsInstructions(here.cleanup));
  const unusedNote = $derived(reads ? '' : here.cleanup === 'none' ? 'Not used while cleanup is off' : 'Not used by Basic cleanup');

  /** "Default" follows Everywhere, so its line in the menu says what that is right now. */
  const withDefault = (now: string, options: { value: string; label: string; description?: string }[]) =>
    [{ value: '', label: 'Default', description: `${now}, from Everywhere` }, ...options];
  const cleanupOptions = $derived(withDefault(cleanupName(base.cleanup), [
    ...CLEANUP_LEVELS.map((level) => ({ value: level.id as string, label: level.name, description: level.desc })),
    // The older level stays listed only while it is in use.
    ...(here.own.cleanup === 'rules' ? [{ value: 'rules', label: cleanupName('rules') }] : []),
  ]));
  const toneOptions = $derived(withDefault(toneName(base.tone), TONES.map((tone) => ({ value: tone.id as string, label: tone.name, description: tone.desc }))));

  async function run(work: Promise<unknown>) {
    try { await work; } catch (error) { onerror(classifyIpcError(error).message); }
  }
  const save = (patch: ContextPatch) => run(saveContextChanges(context.id, patch));

  function pickCleanup(id: string) {
    if (id !== 'rules') void save({ cleanup_intensity: id || null });
  }
  function pickTone(id: string) {
    void save({ tone: id || null });
  }
  /** On a phone, Everywhere is changed here too, because there is no separate Style page. */
  const chooseCleanup = (id: string) => (solo ? void run(saveEverywhereStyle({ cleanup: id })) : pickCleanup(id));
  const chooseTone = (id: string) => (solo ? void run(saveEverywhereStyle({ tone: id })) : pickTone(id));

  let more = $state(false);
  let writing = $state(false);
  let box = $state<HTMLTextAreaElement | null>(null);
  async function toggleInstructions() {
    writing = !writing;
    await tick();
    if (writing) box?.focus({ preventScroll: true });
  }
  function closeInstructions() {
    writing = false;
    flushInstructions();
  }
  // `context` already names the next group while this one leaves, so what was typed stays with its own group.
  const typedFor = untrack(() => context.id);
  /** Null until someone types, so a change made elsewhere shows here and is never written over. */
  let typed = $state<string | null>(null);
  const draft = $derived(typed ?? ownInstructions);
  function flushInstructions() {
    const sent = typed;
    const group = contextsStore.contexts.find((item) => item.id === typedFor);
    if (sent === null || !group) return;
    const next = sent.trim();
    const done = () => { if (typed === sent) typed = null; };
    if (next === (group.custom_instructions?.trim() ?? '')) return done();
    // A save that failed keeps what was typed, and leaving the box tries again.
    void run(saveContextChanges(typedFor, { custom_instructions: next || null }).then(done));
  }
  onDestroy(flushInstructions);

  const formattingValue = $derived(here.own.formatting === null ? '' : here.own.formatting ? 'on' : 'off');
  const formattingOptions = $derived(withDefault(base.formatting ? 'On' : 'Off', [{ value: 'on', label: 'On' }, { value: 'off', label: 'Off' }]));

  const sendValue = $derived(here.own.send === null ? '' : here.own.send ? 'on' : 'off');
  const sendOptions = $derived(withDefault(base.send ? 'On' : 'Off', [{ value: 'on', label: 'On' }, { value: 'off', label: 'Off' }]));
  const sendLabel = $derived(`Press Enter when I say “${contextsStore.sendPhrase}”`);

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

{#snippet notes()}
  {#if here.cleanup === 'rules'}
    <p class="note" role="note"><Icon name="info" size={14} />Basic is an older level that ignores tone and instructions. Once you pick another, it is gone.</p>
  {/if}
  {#each mappingNotes as text (text)}<p class="note"><Icon name="info" size={14} />{text}</p>{/each}
{/snippet}

{#snippet advanced()}
  <div class="line" data-part="formatting">
    <span class="name">Smart spacing and capitalization</span>
    {#if solo}<Toggle checked={here.formatting} label="Smart spacing and capitalization" onchange={(on) => void run(saveEverywhereStyle({ formatting: on }))} />
    {:else}<CompactSelect value={formattingValue} options={formattingOptions} display={formattingValue ? undefined : `${base.formatting ? 'On' : 'Off'} (default)`} label="Smart spacing and capitalization" onchange={(value) => void save({ contextual_formatting_override: value === '' ? null : value === 'off' })} />{/if}
  </div>
  {#if !isMobile}
    <div class="line" data-part="send">
      <span class="name">{sendLabel}</span>
      {#if solo}<Toggle checked={here.send} label={sendLabel} onchange={(on) => void run(saveEverywhereStyle({ send: on }))} />
      {:else}<CompactSelect value={sendValue} options={sendOptions} display={sendValue ? undefined : `${base.send ? 'On' : 'Off'} (default)`} label={sendLabel} onchange={(value) => void save({ send_phrase_override: value === '' ? null : value === 'on' })} />{/if}
    </div>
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
{/snippet}

{#if phone.on}
  <section class="writes phone" aria-label={solo ? 'How it writes' : 'How it writes here'}>
    <PhoneChoice title="Cleanup" value={here.cleanup} options={CLEANUP_LEVELS.map((level) => ({ value: level.id as string, label: level.name }))}
      inherited={solo || here.own.cleanup ? null : 'Same as Everywhere'} fallback={cleanupName(base.cleanup)} onpick={chooseCleanup} onreset={solo ? undefined : () => pickCleanup('')} />
    <PhoneChoice title="Tone" value={here.tone} options={TONES.map((tone) => ({ value: tone.id as string, label: tone.name }))}
      inherited={solo || here.own.tone ? null : 'Same as Everywhere'} note={unusedNote} fallback={toneName(base.tone)} onpick={chooseTone} onreset={solo ? undefined : () => pickTone('')} />
    {@render notes()}
    {@render children?.()}
    <h2 class="ph-section">Instructions</h2>
    <button type="button" class="instruction-text" data-part="instructions" aria-haspopup="dialog" aria-label="Edit instructions" onclick={() => { writing = true; }}>
      {#if draft.trim()}<span dir="auto">{draft}</span>{:else}<span class="none">None. Tap to write some.</span>{/if}
      {#if unusedNote && draft.trim()}<span class="count">{unusedNote}</span>{/if}
    </button>
    {@render advanced()}
  </section>
  {#if writing}
    <Dialog title="Instructions for {context.name}" class="sheet-text" initialFocus={() => box} onclose={closeInstructions}>
      <textarea bind:this={box} data-autofocus aria-label="Instructions" id="context-custom-instructions" class="ph-textarea" placeholder="Always write dates as DD/MM/YYYY." value={draft} oninput={(event) => { typed = event.currentTarget.value; }} maxlength={INSTRUCTIONS_LIMIT} rows="5" dir="auto"></textarea>
      {#snippet footer()}
        <span class="left" role="status">{INSTRUCTIONS_LIMIT - draft.length} left</span>
        <button type="button" class="btn-primary" onclick={closeInstructions}>Save</button>
      {/snippet}
    </Dialog>
  {/if}
{:else}
<section class="writes" aria-label={solo ? 'How it writes' : 'How it writes here'}>
  {#if solo}
    <button type="button" class="line opens" data-part="style" onclick={openStylePage}>
      <span class="name">Style</span><span class="now">{cleanupName(here.cleanup)}{reads ? `, ${toneName(here.tone)}` : ''}</span><Icon name="chevronRight" size={15} />
    </button>
  {:else}
    <div class="line" data-part="cleanup">
      <span class="name">Cleanup</span>
      <CompactSelect value={here.own.cleanup ?? ''} options={cleanupOptions} display={here.own.cleanup ? undefined : `${base.cleanup === 'rules' ? 'Basic' : cleanupName(base.cleanup)} (default)`} label="Cleanup" menuMinWidth={250} onchange={pickCleanup} />
    </div>
    <div class="line" data-part="tone">
      <span class="name">Tone{#if unusedNote}<small>{unusedNote}</small>{/if}</span>
      <CompactSelect value={here.own.tone ?? ''} options={toneOptions} display={here.own.tone ? undefined : `${toneName(base.tone)} (default)`} label="Tone" menuMinWidth={250} onchange={pickTone} />
    </div>
  {/if}
  <button type="button" class="line opens" data-part="instructions" aria-expanded={writing} aria-controls={writing ? 'context-instructions' : undefined} onclick={toggleInstructions}>
    <span class="name">Instructions</span><span class="now" title={ownInstructions || undefined}>{writing ? '' : ownInstructions || 'None'}</span><Icon name="chevronDown" size={15} />
  </button>
  {#if writing}
    <div id="context-instructions" class="instructions" transition:unfold>
      <textarea bind:this={box} aria-label="Instructions" id="context-custom-instructions" class="ui-input scrollbar-standard" placeholder="Always write dates as DD/MM/YYYY." value={draft} oninput={(event) => { typed = event.currentTarget.value; }} maxlength={INSTRUCTIONS_LIMIT} rows="2" spellcheck="false" dir="auto" onblur={flushInstructions}></textarea>
      {#if unusedNote}<span class="count">{unusedNote}</span>{/if}
      {#if draft.length >= INSTRUCTIONS_LIMIT}<span class="count" role="status">{INSTRUCTIONS_LIMIT} characters is the limit</span>{/if}
    </div>
  {/if}

  {@render notes()}

  <button type="button" class="line opens" data-part="more" aria-expanded={more} aria-controls={more ? 'context-more' : undefined} onclick={() => { more = !more; }}>
    <span class="name">More options</span><span class="now"></span><Icon name="chevronDown" size={15} />
  </button>
  {#if more}
    <div id="context-more" transition:unfold>
      {@render advanced()}
    </div>
  {/if}
</section>
{/if}

<style>
  .instruction-text { display: flex; flex-direction: column; gap: 6px; width: 100%; min-height: 48px; margin: 0; padding: 0; border: 0; background: none; color: var(--ink); font: inherit; font-size: 17px; line-height: 1.5; text-align: left; white-space: pre-wrap; overflow-wrap: anywhere; }
  .instruction-text:active { opacity: 0.6; }
  .instruction-text .none { color: var(--ink-mute); }
  .left { flex: 1 1 auto; color: var(--ink-mute); font-size: 14px; font-variant-numeric: tabular-nums; }
  .line { position: relative; display: flex; align-items: center; justify-content: space-between; gap: var(--s-4); width: 100%; min-height: 52px; }
  .line::before { content: ''; position: absolute; top: 0; left: 0; right: 0; height: 1px; background: var(--line-soft); }
  .writes > .line:first-child::before { display: none; }
  .name { flex: 0 1 auto; min-width: 0; color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; line-height: 1.4; }
  .name small { display: block; color: var(--ink-mute); font-size: var(--fs-small); font-weight: 400; }

  /* The whole row opens, and its value sits where the other rows show their choice. */
  .opens { width: calc(100% + 2 * var(--s-3)); margin: 0 calc(-1 * var(--s-3)); padding: 0 var(--s-3); border: 0; border-radius: var(--r-sm); background: transparent; font: inherit; text-align: left; cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  .opens::before { left: var(--s-3); right: var(--s-3); }
  .opens .name { flex: none; font-weight: 500; }
  .now { flex: 0 1 auto; min-width: 0; max-width: 60%; margin-left: auto; overflow: hidden; color: var(--ink-mute); font-size: var(--fs-body); text-overflow: ellipsis; white-space: nowrap; }
  .opens :global(svg) { flex: 0 0 auto; margin-left: calc(-1 * var(--s-2)); color: var(--ink-faint); transition: transform var(--ui-duration-fast) var(--ui-ease-out); }
  .opens[aria-expanded='true'] :global(svg) { transform: rotate(180deg); }
  @media (hover: hover) { .opens:hover { background: var(--control-hover); } }
  .opens:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }

  .instructions { display: grid; gap: var(--s-2); padding: var(--s-1) 0 var(--s-4); }
  .instructions textarea { display: block; box-sizing: border-box; width: 100%; min-height: 60px; line-height: 1.5; resize: vertical; }
  .count { color: var(--ink-mute); font-size: var(--fs-small); }

  .note { display: flex; align-items: flex-start; gap: 7px; margin: var(--s-2) 0 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; }
  .note :global(svg) { flex: 0 0 auto; margin-top: 2px; }
</style>
