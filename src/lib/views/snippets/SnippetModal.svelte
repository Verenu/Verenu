<script lang="ts">
  import { phone } from '../../phone/phone.svelte';
  import { untrack } from 'svelte';
  import { invoke } from '../../tauri';
  import { formatIpcError, type Snippet } from '../../stores';
  import Dialog from '../../components/Dialog.svelte';
  import FormField from '../contexts/FormField.svelte';
  import { EVERYWHERE_ID } from '../../contextsStore.svelte';
  import { autoGrow, countCodePoints, normalizeText, requireCreatedRecordMeta, TRIGGER_LIMIT } from './helpers';

  let {
    mode,
    snippet,
    contextId,
    onClose,
    onSaved,
  }: {
    mode: 'add' | 'edit';
    snippet?: Snippet;
    contextId?: number | null;
    onClose: () => void;
    onSaved: (snippet: Snippet) => void;
  } = $props();

  let draftTrigger = $state(untrack(() => snippet?.trigger ?? ''));
  let draftExpansion = $state(untrack(() => snippet?.expansion ?? ''));
  let draftInstructions = $state(untrack(() => snippet?.instructions ?? ''));
  let saving = $state(false);
  let saveError = $state('');
  let conflictContexts = $state<ContextAssignment[]>([]);
  let conflictSnippet = $state<Snippet | null>(null);
  let movingExisting = $state(false);
  let triggerInput = $state<HTMLInputElement | null>(null);
  let expansionEl = $state<HTMLTextAreaElement | null>(null);
  let instructionsEl = $state<HTMLTextAreaElement | null>(null);

  type ContextAssignment = {
    id: number;
    name: string;
    is_everywhere: boolean;
  };

  const hasEverywhereConflict = $derived(
    mode === 'add'
      && contextId != null
      && contextId !== EVERYWHERE_ID
      && conflictSnippet != null
      && conflictContexts.some((context) => context.is_everywhere),
  );

  function conflictLocation() {
    const names = conflictContexts.map((context) => context.is_everywhere ? 'Everywhere' : context.name);
    if (names.length <= 1) return names[0] ?? '';
    if (names.length === 2) return `${names[0]} and ${names[1]}`;
    return `${names.slice(0, -1).join(', ')}, and ${names[names.length - 1]}`;
  }

  function findConflictContexts(trigger: string): Promise<ContextAssignment[]> {
    return invoke<ContextAssignment[]>('get_snippet_entry_contexts', { trigger });
  }

  async function saveModal() {
    if (triggerInput) draftTrigger = triggerInput.value;
    if (expansionEl) draftExpansion = expansionEl.value;
    if (instructionsEl) draftInstructions = instructionsEl.value;

    const t = draftTrigger.trim();
    const e = normalizeText(draftExpansion);
    const i = normalizeText(draftInstructions);
    if (!t || !e) {
      saveError = t ? 'Enter the text Verenu should write.' : 'Enter the phrase you want to say.';
      (t ? expansionEl : triggerInput)?.focus();
      return;
    }
    if (countCodePoints(t) > TRIGGER_LIMIT) {
      saveError = `Use ${TRIGGER_LIMIT} characters or fewer for what you say.`;
      return;
    }
    saving = true;
    saveError = '';
    conflictContexts = [];
    conflictSnippet = null;
    try {
      if (mode === 'add') {
        const created = requireCreatedRecordMeta(await invoke<unknown>('create_snippet', {
          trigger: t,
          expansion: e,
          instructions: i,
          contextId: contextId ?? null,
        }));
        onSaved({
          id: created.id,
          trigger: t,
          expansion: e,
          instructions: i,
          use_count: 0,
          created_at: created.created_at,
        });
      } else if (mode === 'edit' && snippet) {
        await invoke('edit_snippet', { id: snippet.id, trigger: t, expansion: e, instructions: i,
          expected: { trigger: snippet.trigger, expansion: snippet.expansion, instructions: snippet.instructions } });
        onSaved({
          ...snippet,
          trigger: t,
          expansion: e,
          instructions: i,
        });
      }
      onClose();
    } catch (err) {
      const msg = formatIpcError(err);
      const isDuplicate = msg.includes('UNIQUE') || msg.toLowerCase().includes('already exists');
      if (mode === 'add' && contextId != null && contextId !== EVERYWHERE_ID && isDuplicate) {
        try {
          const [contexts, snippets] = await Promise.all([
            findConflictContexts(t), invoke<Snippet[]>('get_snippets'),
          ]);
          conflictSnippet = snippets.find((entry) => entry.trigger === t) ?? null;
          conflictContexts = contexts;
        } catch {
          conflictContexts = [];
        }
      }
      saveError = conflictContexts.length > 0
        ? `"${t}" is already in ${conflictLocation()}.${hasEverywhereConflict ? ' Move it here?' : ''}`
        : isDuplicate
          ? 'You already have a snippet for that phrase.'
          : msg;
    }
    finally { saving = false; }
  }

  async function moveExistingToContext() {
    if (mode !== 'add' || contextId == null || contextId === EVERYWHERE_ID) return;
    const trigger = (triggerInput?.value ?? draftTrigger).trim();
    if (expansionEl) draftExpansion = expansionEl.value;
    if (instructionsEl) draftInstructions = instructionsEl.value;
    const expansion = normalizeText(draftExpansion);
    const instructions = normalizeText(draftInstructions);
    movingExisting = true;
    saveError = '';
    try {
      const existing = conflictSnippet;
      if (!existing || existing.trigger !== trigger) throw new Error('The phrase changed. Save again to check for a snippet with the same one.');
      const updated = await invoke<Snippet>('move_snippet_entry_to_context', {
        trigger, contextId,
        edit: { id: existing.id, expansion, instructions,
          expected: { trigger: existing.trigger, expansion: existing.expansion, instructions: existing.instructions } },
      });
      onSaved(updated);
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

  $effect(() => {
    draftExpansion;
    autoGrow(expansionEl);
  });

  $effect(() => {
    draftInstructions;
    autoGrow(instructionsEl);
  });
</script>

<svelte:window onkeydown={handleKeydown} />

<Dialog title={mode === 'add' ? 'New snippet' : 'Edit snippet'} width={480} class="modal-card snippet-modal-card" initialFocus={() => triggerInput} onclose={onClose}>
  <FormField label="When you say" forId="trigger-input" value={draftTrigger} limit={TRIGGER_LIMIT} hint="Separate more than one phrase with commas.">
    <input id="trigger-input" class="ui-input" type="text" placeholder="e.g. my email, my e-mail" bind:value={draftTrigger} bind:this={triggerInput} autocomplete="off" spellcheck="false" aria-describedby="trigger-input-hint" />
  </FormField>
  <FormField label="Verenu writes" forId="expansion-input">
    <textarea id="expansion-input" class="ui-input scrollbar-standard" placeholder="e.g. hello@example.com" bind:value={draftExpansion} bind:this={expansionEl} rows="3" spellcheck="false"></textarea>
  </FormField>
  <FormField label="Instructions for cleanup" optional forId="instructions-input" hint="Used only when you say this snippet, and only with AI cleanup.">
    <textarea id="instructions-input" class="ui-input scrollbar-standard" placeholder="e.g. Don't add a period at the end of this phrase." bind:value={draftInstructions} bind:this={instructionsEl} rows="2" spellcheck="false" aria-describedby="instructions-input-hint"></textarea>
  </FormField>

  {#if saveError}
    <div class="save-error" role="alert">
      <span>{saveError}</span>
      {#if hasEverywhereConflict}<button class="btn-ghost btn-compact conflict-move-btn" type="button" onclick={() => void moveExistingToContext()} disabled={movingExisting}>{movingExisting ? 'Moving…' : 'Move it here'}</button>{/if}
    </div>
  {/if}

  {#snippet footer()}
    {#if !phone.on}<button type="button" class="btn-ghost" onclick={onClose}>Cancel</button>{/if}
    <button type="button" class="btn-primary" onclick={() => void saveModal()} disabled={saving}>{mode === 'add' ? 'Add snippet' : 'Save changes'}</button>
  {/snippet}
</Dialog>

<style>
  textarea { min-height: 60px; line-height: 1.5; resize: none; }
  .save-error { display: flex; align-items: center; justify-content: space-between; gap: var(--s-3); margin-top: var(--s-4); color: var(--danger); font-size: var(--fs-small); line-height: 1.5; overflow-wrap: anywhere; }
  .conflict-move-btn { flex: 0 0 auto; }
</style>
