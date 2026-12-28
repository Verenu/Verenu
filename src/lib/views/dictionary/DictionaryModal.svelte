<script lang="ts">
  import { phone } from '../../phone/phone.svelte';
  import { onMount, untrack } from 'svelte';
  import { fade } from 'svelte/transition';
  import { invoke } from '../../tauri';
  import { formatIpcError, type DictionaryEntry } from '../../stores';
  import { EVERYWHERE_ID } from '../../contextsStore.svelte';
  import { dictionaryEntryId, editContextDictionaryEntry } from '../../contextDictionary';
  import { MOTION_MS, motionMs } from '../../motion';
  import Dialog from '../../components/Dialog.svelte';
  import Disclosure from '../../components/Disclosure.svelte';
  import Segmented from '../../components/Segmented.svelte';
  import FormField from '../contexts/FormField.svelte';
  import { countCodePoints, MISTAKE_LIMIT, requireCreatedRecordMeta, TERM_LIMIT } from './helpers';

  let {
    mode,
    entry,
    contextId,
    contextScoped = false,
    onClose,
    onSaved,
    onGoToSnippets,
  }: {
    mode: 'add' | 'edit';
    entry?: DictionaryEntry;
    contextId?: number | null;
    contextScoped?: boolean;
    onClose: () => void;
    onSaved: (entry: DictionaryEntry) => void;
    onGoToSnippets: () => void;
  } = $props();

  let draftTerm = $state(untrack(() => entry?.term ?? ''));
  const originalMistake = untrack(() => entry?.inherited_from_everywhere && contextId != null
    ? (entry.context_corrections ?? []).map((correction) => correction.mistake).join(', ') || null
    : entry?.mistake ?? null);
  let draftMistake = $state(originalMistake ?? '');
  let replacementConfidence = $state<NonNullable<DictionaryEntry['replacement_confidence']>>(untrack(() => entry?.replacement_confidence ?? 'default'));
  let saving = $state(false);
  let saveError = $state('');
  let conflictContexts = $state<ContextAssignment[]>([]);
  let movingExisting = $state(false);
  let termInput = $state<HTMLInputElement | null>(null);
  let mistakeInput = $state<HTMLInputElement | null>(null);

  type ContextAssignment = {
    id: number;
    name: string;
    is_everywhere: boolean;
  };

  const hasEverywhereConflict = $derived(
    mode === 'add'
      && contextId != null
      && contextId !== EVERYWHERE_ID
      && conflictContexts.some((context) => context.is_everywhere),
  );
  // The context pages say "word", the older Dictionary page still says "term".
  const noun = $derived(contextId != null ? 'word' : 'term');
  const inheritedTerm = $derived(contextScoped && contextId !== EVERYWHERE_ID && Boolean(entry?.inherited_from_everywhere));

  /** Other groups that use this word, since editing it here edits it there. */
  let sharedWith = $state('');
  onMount(() => {
    if (mode !== 'edit' || !contextScoped || inheritedTerm || !entry) return;
    findConflictContexts(entry.term)
      .then((contexts) => { sharedWith = nameContexts((contexts ?? []).filter((context) => context.id !== contextId)); })
      .catch(() => {});
  });

  const conflictLocation = () => nameContexts(conflictContexts);
  function nameContexts(contexts: ContextAssignment[]) {
    const names = contexts.map((context) => context.is_everywhere ? 'Everywhere' : context.name);
    if (names.length <= 1) return names[0] ?? '';
    if (names.length === 2) return `${names[0]} and ${names[1]}`;
    return `${names.slice(0, -1).join(', ')}, and ${names[names.length - 1]}`;
  }

  function findConflictContexts(term: string): Promise<ContextAssignment[]> {
    return invoke<ContextAssignment[]>('get_dictionary_entry_contexts', { term });
  }

  async function saveModal() {
    if (termInput) draftTerm = termInput.value;
    if (mistakeInput) draftMistake = mistakeInput.value;

    const term = draftTerm.trim();
    const mistakeValue = draftMistake.trim();
    const mistake = mistakeValue || null;
    if (!term) { saveError = `Enter the ${noun} first.`; termInput?.focus(); return; }
    if (countCodePoints(term) > TERM_LIMIT) {
      saveError = `Use ${TERM_LIMIT} characters or fewer. For longer text, add a snippet.`;
      return;
    }
    if (mistake && countCodePoints(mistake) > MISTAKE_LIMIT) {
      saveError = `Use ${MISTAKE_LIMIT} characters or fewer for "Often heard as".`;
      return;
    }
    saving = true; saveError = '';
    conflictContexts = [];
    try {
      if (mode === 'add') {
        const created = requireCreatedRecordMeta(
          await invoke<unknown>('create_dictionary_entry', { term, mistake, contextId: contextId ?? null }),
        );
        onSaved({
          id: created.id,
          dictionary_id: created.dictionary_id ?? created.id,
          context_id: contextId ?? null,
          correction_id: created.correction_id ?? null,
          term,
          mistake,
          auto_learned: false,
          correction_count: 0,
          confidence_tier: 'manual',
          last_seen_at: null,
          created_at: created.created_at,
        });
      } else if (mode === 'edit' && entry) {
        if (contextId != null) {
          await editContextDictionaryEntry(entry, contextId, term, mistake, { term: entry.term, mistake: originalMistake, replacement_confidence: entry.replacement_confidence ?? 'default' }, replacementConfidence);
        } else {
          await invoke('edit_dictionary_entry', { id: dictionaryEntryId(entry), term, mistake, replacementConfidence, expected: { term: entry.term, mistake: entry.mistake, replacement_confidence: entry.replacement_confidence ?? 'default' } });
        }
        onSaved({
          ...entry,
          dictionary_id: dictionaryEntryId(entry),
          context_id: contextId ?? entry.context_id,
          term,
          mistake,
          replacement_confidence: replacementConfidence,
        });
      }
      onClose();
    } catch (err) {
      const msg = formatIpcError(err);
      const isDuplicate = msg.toLowerCase().includes('unique') || msg.toLowerCase().includes('already exists');
      if (mode === 'add' && contextId != null && contextId !== EVERYWHERE_ID && isDuplicate) {
        try {
          conflictContexts = await findConflictContexts(term);
        } catch {
          conflictContexts = [];
        }
      }
      const normalizedMessage = msg.toLowerCase();
      saveError = conflictContexts.length > 0
        ? `"${term}" is already in ${conflictLocation()}.${hasEverywhereConflict ? ' Move it here?' : ''}`
        : normalizedMessage.includes('unique') || normalizedMessage.includes('already exists')
          ? `That ${noun} is already in your vocabulary.`
          : msg;
    } finally { saving = false; }
  }

  async function moveExistingToContext() {
    if (mode !== 'add' || contextId == null || contextId === EVERYWHERE_ID) return;
    const term = (termInput?.value ?? draftTerm).trim();
    movingExisting = true;
    saveError = '';
    try {
      const moved = await invoke<DictionaryEntry>('move_dictionary_entry_by_term_to_context', {
        term,
        contextId,
      });
      onSaved(moved);
      onClose();
    } catch (err) {
      saveError = formatIpcError(err);
    } finally {
      movingExisting = false;
    }
  }

  function handleKeydown(e: KeyboardEvent) {
    if (e.key !== 'Enter' || e.isComposing || saving) return;
    // Enter alone saves from a one-line field, and starts a new line in the bigger ones.
    if (e.ctrlKey || e.metaKey || e.target instanceof HTMLInputElement) { e.preventDefault(); void saveModal(); }
  }
</script>

<svelte:window onkeydown={handleKeydown} />

<Dialog title={`${mode === 'add' ? 'Add' : 'Edit'} ${noun}`} width={440} class="modal-card" initialFocus={() => (inheritedTerm ? mistakeInput : termInput)} onclose={onClose}>
  <FormField label={noun === 'word' ? 'Word or name' : 'Term'} forId="dict-term" value={draftTerm} limit={TERM_LIMIT}
    hint={inheritedTerm ? 'This one comes from Everywhere, so you can only rename it there.' : sharedWith ? `Also changes in ${sharedWith}.` : ''}>
    <input id="dict-term" class="ui-input" type="text" placeholder="e.g. Kubernetes, Björk, ChatGPT" bind:value={draftTerm} bind:this={termInput} autocomplete="off" spellcheck="false" readonly={inheritedTerm} aria-describedby={inheritedTerm || sharedWith ? 'dict-term-hint' : undefined} />
  </FormField>
  <FormField label="Often heard as" optional forId="dict-mistake" value={draftMistake} limit={MISTAKE_LIMIT}
    hint={contextScoped ? 'What Verenu writes by mistake, separated by commas. These only apply in this group.' : 'What Verenu writes by mistake, separated by commas.'}>
    <input id="dict-mistake" class="ui-input" type="text" placeholder="e.g. koobernetes, koobernettis" bind:value={draftMistake} bind:this={mistakeInput} autocomplete="off" spellcheck="false" aria-describedby="dict-mistake-hint" />
  </FormField>
  {#if mode === 'edit'}
    <Disclosure label="More options" id="dict-more" class="word-more">
      <div class="confidence-title">Confidence needed to replace</div>
      <Segmented value={replacementConfidence} label="Confidence needed to replace" onchange={(value) => { replacementConfidence = value; }}
        options={[{ value: 'low', label: 'Low' }, { value: 'default', label: 'Default' }, { value: 'high', label: 'High' }]} />
      <p class="confidence-hint">{replacementConfidence === 'high' ? `Only when the sentence clearly calls for this ${noun}. Needs AI cleanup.` : replacementConfidence === 'low' ? 'Whenever it could fit.' : 'When it likely fits.'}</p>
    </Disclosure>
  {/if}

  {#if saveError}
    <div class="save-error" role="alert">
      <span>{saveError}</span>
      {#if hasEverywhereConflict}<button class="btn-ghost btn-compact conflict-move-btn" type="button" onclick={() => void moveExistingToContext()} disabled={movingExisting}>{movingExisting ? 'Moving…' : 'Move it here'}</button>{/if}
    </div>
  {:else if draftTerm.length >= TERM_LIMIT}
    <p class="nudge" in:fade={{ duration: motionMs(MOTION_MS.fast) }}>For longer text, <button type="button" class="ui-link snippet-nudge" onclick={onGoToSnippets}>add a snippet</button> instead.</p>
  {/if}

  {#snippet footer()}
    {#if !phone.on}<button type="button" class="btn-ghost" onclick={onClose}>Cancel</button>{/if}
    <button type="button" class="btn-primary" onclick={() => void saveModal()} disabled={saving}>{mode === 'add' ? `Add ${noun}` : 'Save changes'}</button>
  {/snippet}
</Dialog>

<style>
  .confidence-title { margin: var(--s-2) 0 6px; color: var(--ink-strong); font-size: var(--fs-small); font-weight: 500; }
  .confidence-hint { margin: 6px 0 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.5; text-wrap: pretty; }
  .save-error { display: flex; align-items: center; justify-content: space-between; gap: var(--s-3); margin-top: var(--s-4); color: var(--danger); font-size: var(--fs-small); line-height: 1.5; overflow-wrap: anywhere; }
  .conflict-move-btn { flex: 0 0 auto; }
  .nudge { margin: var(--s-4) 0 0; color: var(--ink-soft); font-size: var(--fs-small); }
  :global(.word-more) { margin-top: var(--s-4); }
</style>
