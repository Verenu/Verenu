<script lang="ts">
  import { formatIpcError } from '../../errors';
  import { onMount } from 'svelte';
  import { invoke } from '../../tauri';
  import { listenForSyncCompletion } from '../../syncStore.svelte';
  import { isAndroid } from '../../platform';
  import Toggle from '../Toggle.svelte';
  import Disclosure from '../Disclosure.svelte';
  import CompactSelect from '../CompactSelect.svelte';
  import { appStore } from '../../stores.svelte';
  import { openStylePage } from '../../navigation.svelte';
  import {
    loadSettingsSnapshot,
    saveSetting,
    saveSettingIfUnchanged,
    type SettingsSnapshot,
    type SettingsValueMap,
    type WritableSettingKey,
  } from '../../settings';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import InfoTip from '../InfoTip.svelte';
  import { cleanSendPhrase, DEFAULT_SEND_PHRASE, isCommonWord, isSendPhrase, SEND_PHRASE_LIMIT } from '../../sendPhrase';

  let settingsBaseline: SettingsSnapshot | null = null;
  type ReviewCandidate = { kind: 'dictionary' | 'correction'; row_uuid: string; origin: string; origin_seq: number; value: { term?: string; mistake?: string; replacement_confidence?: string; correction_count?: number; confidence_tier?: string } };
  type ExpirationStatus = { days: number | null; paused_for_sync: boolean; deleted: Array<{ request_id: string; term: string; deleted_at: string }>; reviews: Array<{ context_uuid: string; dictionary_uuid: string; term: string; reason: string; context_name: string | null; candidates: ReviewCandidate[] }> };
  let expiration = $state<ExpirationStatus>({ days: null, paused_for_sync: false, deleted: [], reviews: [] });
  let expirationError = $state('');
  let expirationNotice = $state('');
  let expirationSaving = $state(false);
  let expirationLoadState = $state<'loading' | 'ready' | 'unavailable'>('loading');
  let expirationRequestGeneration = 0;
  const expirationOptions = [
    { value: 'off', label: 'Off' },
    ...Array.from({ length: 54 }, (_, i) => ({ value: String(i + 7), label: `${i + 7} days` })),
  ];

  async function loadExpiration() {
    const generation = ++expirationRequestGeneration;
    try {
      const status = await invoke<ExpirationStatus>('get_vocabulary_expiration');
      if (generation !== expirationRequestGeneration) return;
      expiration = { ...status, reviews: (status.reviews ?? []).map((review) => ({ ...review, candidates: review.candidates ?? [] })) };
      if (expirationLoadState === 'unavailable') expirationError = '';
      expirationLoadState = 'ready';
    } catch (err) {
      if (generation !== expirationRequestGeneration) return;
      expirationLoadState = 'unavailable';
      throw err;
    }
  }

  async function changeExpiration(value: string) {
    if (expirationSaving) return;
    expirationRequestGeneration++;
    expirationSaving = true;
    expirationError = '';
    expirationNotice = '';
    let applied = false;
    try {
      await invoke('set_vocabulary_expiration', { days: value === 'off' ? null : Number(value) });
      applied = true;
      await loadExpiration();
    } catch (err) {
      expirationLoadState = 'unavailable';
      expirationError = formatIpcError(err, applied ? 'Policy saved, but its status could not be refreshed' : 'Could not save vocabulary expiration');
    } finally {
      expirationSaving = false;
    }
  }

  async function restoreVocabulary(requestId: string) {
    expirationRequestGeneration++;
    expirationSaving = true;
    expirationError = '';
    expirationNotice = '';
    let applied = false;
    try {
      await invoke('restore_expired_vocabulary', { requestId });
      applied = true;
      await loadExpiration();
    } catch (err) {
      expirationLoadState = 'unavailable';
      expirationError = formatIpcError(err, applied ? 'Vocabulary restored, but its status could not be refreshed' : 'Could not restore vocabulary');
    } finally {
      expirationSaving = false;
    }
  }

  async function acknowledgeReview(contextUuid: string, dictionaryUuid: string) {
    expirationRequestGeneration++;
    expirationSaving = true;
    expirationError = '';
    expirationNotice = '';
    let applied = false;
    try {
      await invoke('acknowledge_vocabulary_review', { contextUuid, dictionaryUuid });
      applied = true;
      await loadExpiration();
    } catch (err) {
      expirationLoadState = 'unavailable';
      expirationError = formatIpcError(err, applied ? 'Review saved, but its status could not be refreshed' : 'Could not mark vocabulary as reviewed');
    } finally {
      expirationSaving = false;
    }
  }

  async function restoreReviewCandidate(contextUuid: string, candidate: ReviewCandidate) {
    expirationRequestGeneration++;
    expirationSaving = true;
    expirationError = '';
    expirationNotice = '';
    let applied = false;
    try {
      await invoke('restore_vocabulary_review_payload', { contextUuid, kind: candidate.kind, rowUuid: candidate.row_uuid, origin: candidate.origin, originSeq: candidate.origin_seq });
      applied = true;
      await loadExpiration();
      expirationNotice = 'Saved change restored. The saved copy remains available for review.';
    } catch (err) {
      expirationLoadState = 'unavailable';
      expirationError = formatIpcError(err, applied ? 'Saved change restored, but its status could not be refreshed' : 'Could not restore the saved change');
    } finally {
      expirationSaving = false;
    }
  }

  async function discardReviewCandidate(candidate: ReviewCandidate) {
    if (!window.confirm('Discard this saved change from all Contexts and synced devices? This cannot be undone.')) return;
    expirationRequestGeneration++;
    expirationSaving = true;
    expirationError = '';
    expirationNotice = '';
    let applied = false;
    try {
      await invoke('discard_vocabulary_review_payload', { kind: candidate.kind, rowUuid: candidate.row_uuid, origin: candidate.origin, originSeq: candidate.origin_seq });
      applied = true;
      await loadExpiration();
    } catch (err) {
      expirationLoadState = 'unavailable';
      expirationError = formatIpcError(err, applied ? 'Saved change discarded, but its status could not be refreshed' : 'Could not discard the saved change');
    } finally {
      expirationSaving = false;
    }
  }

  let lastSave: Promise<unknown> = Promise.resolve();
  /** One save at a time. Each one says which value it replaces, and only a finished save knows that. */
  function saveTextSetting<K extends WritableSettingKey>(key: K, value: SettingsValueMap[K]): Promise<void> {
    const save = lastSave.then(() => replaceTextSetting(key, value));
    lastSave = save.catch(() => {});
    return save;
  }

  async function replaceTextSetting<K extends WritableSettingKey>(key: K, value: SettingsValueMap[K]) {
    const baseline = settingsBaseline;
    if (!baseline) throw new Error('Settings are still loading.');
    if (key === 'send_phrase' && value === (baseline.send_phrase ?? DEFAULT_SEND_PHRASE)) return;
    const keys: WritableSettingKey[] = key === 'contextual_formatting_enabled'
      ? ['contextual_formatting_enabled', 'contextual_caps_enabled', 'auto_spacing_enabled'] : [key];
    const expected = Object.fromEntries(keys.map(name => [name, baseline[name as keyof SettingsSnapshot] ?? null]));
    try {
      await saveSettingIfUnchanged(key, value, expected);
      for (const name of keys) Object.assign(baseline, { [name]: value });
    } catch (error) {
      if (String(error).includes('Settings changed while you were editing')) {
        window.dispatchEvent(new CustomEvent('verenu:agent-settings-changed', { detail: keys }));
      }
      throw error;
    }
  }

  let contextualFormatting = $state(true);
  let capsLockUppercase = $state(false);
  let voiceCommands = $state(false);
  let autoLearn = $state(false);
  let sendOn = $state(false);
  let sendPhrase = $state(DEFAULT_SEND_PHRASE);
  /** Null while nobody is editing, so a phrase synced from another device shows here. */
  let sendDraft = $state<string | null>(null);
  let sendError = $state(false);
  let sendMessage = $state('');
  const sendEmpty = $derived(sendDraft !== null && !isSendPhrase(sendDraft));
  const sendCommon = $derived(isCommonWord(sendDraft ?? sendPhrase));
  let learned = $state({ promotions: 0, low_confidence_rejections: 0, anchor_misses: 0 });
  const skipped = $derived(learned.low_confidence_rejections + learned.anchor_misses);

  let cleanupError = $state(false);
  let contextualFormattingError = $state(false);
  let capsLockUppercaseError = $state(false);
  let voiceCommandsError = $state(false);
  let autoLearnError = $state(false);
  let voiceCommandsSaving = $state(false);
  let voiceCommandsMessage = $state('');
  let voiceCommandsDetailsOpen = $state(false);
  let deletedOpen = $state(false);

  async function loadSettings() {
    const cleanupVersion = appStore.cleanupChangeVersion;
    try {
      const settings = await loadSettingsSnapshot();
      settingsBaseline = settings;
      if (cleanupVersion === appStore.cleanupChangeVersion) appStore.cleanupEnabled = settings.cleanup_enabled ?? true;
      contextualFormatting = settings.contextual_formatting_enabled ?? true;
      capsLockUppercase = settings.caps_lock_uppercase_enabled ?? false;
      voiceCommands = settings.voice_commands_enabled ?? false;
      autoLearn = settings.auto_learn_enabled ?? false;
      sendOn = settings.send_phrase_enabled ?? false;
      sendPhrase = settings.send_phrase ?? DEFAULT_SEND_PHRASE;
    } catch (err) {
      console.error('TextSection load failed:', err);
    }
    try {
      learned = (await invoke<typeof learned | null>('get_auto_learn_status_summary')) ?? learned;
    } catch (err) {
      console.error('TextSection auto-learn status failed:', err);
    }
    try { await loadExpiration(); }
    catch (err) { expirationError = formatIpcError(err, 'Could not load vocabulary expiration'); }
  }

  async function applyCleanup(value: boolean) {
    const version = ++appStore.cleanupChangeVersion;
    const previous = appStore.cleanupEnabled;
    appStore.cleanupEnabled = value;
    try {
      await saveTextSetting('cleanup_enabled', value);
      const refreshVersion = ++appStore.cleanupChangeVersion;
      const persisted = await invoke<boolean | null>('get_setting', { key: 'cleanup_enabled' });
      if (refreshVersion === appStore.cleanupChangeVersion) appStore.cleanupEnabled = persisted ?? true;
    } catch (err) {
      if (version === appStore.cleanupChangeVersion) appStore.cleanupEnabled = previous;
      cleanupError = true;
      console.error('save cleanup_enabled failed:', err);
    }
  }

  let confirmCleanupOff = $state(false);

  function handleCleanup(value: boolean) {
    if (!value) {
      confirmCleanupOff = true;
      return;
    }
    applyCleanup(true);
  }

  async function confirmCleanupOffAction() {
    confirmCleanupOff = false;
    await applyCleanup(false);
  }

  async function handleContextualFormatting(value: boolean) {
    contextualFormatting = value;
    try {
      await saveTextSetting('contextual_formatting_enabled', value);
    } catch (err) {
      contextualFormatting = !value;
      contextualFormattingError = true;
      console.error('save contextual_formatting_enabled failed:', err);
    }
  }

  async function handleCapsLockUppercase(value: boolean) {
    capsLockUppercase = value;
    try {
      await saveTextSetting('caps_lock_uppercase_enabled', value);
    } catch (err) {
      capsLockUppercase = !value;
      capsLockUppercaseError = true;
      console.error('save caps_lock_uppercase_enabled failed:', err);
    }
  }

  async function handleVoiceCommands(value: boolean) {
    voiceCommandsSaving = true;
    voiceCommandsMessage = '';
    try {
      await saveTextSetting('voice_commands_enabled', value);
      voiceCommands = value;
    } catch (err) {
      voiceCommandsError = true;
      voiceCommandsMessage = formatIpcError(err, 'Could not save voice commands');
    } finally {
      voiceCommandsSaving = false;
    }
  }

  async function handleSendOn(value: boolean) {
    sendOn = value;
    sendMessage = '';
    try {
      await saveTextSetting('send_phrase_enabled', value);
    } catch (err) {
      sendOn = !value;
      sendError = true;
      sendMessage = formatIpcError(err, 'Could not save this setting');
    }
  }

  async function saveSendPhrase() {
    const typed = sendDraft;
    if (typed === null || !isSendPhrase(typed)) return;
    const next = cleanSendPhrase(typed);
    sendMessage = '';
    try {
      await saveTextSetting('send_phrase', next);
      sendPhrase = next;
      if (sendDraft === typed) sendDraft = null;
    } catch (err) {
      sendMessage = formatIpcError(err, 'Could not save the phrase');
    }
  }

  async function handleAutoLearn(value: boolean) {
    autoLearn = value;
    try {
      await saveSetting('auto_learn_enabled', value);
    } catch (err) {
      autoLearn = !value;
      autoLearnError = true;
      console.error('save auto_learn_enabled failed:', err);
    }
  }

  onMount(() => {
    let unlisten: (() => void) | undefined;
    let active = true;
    listenForSyncCompletion(() => {
      if (active && !expirationSaving) {
        void loadExpiration().catch(err => {
          if (active) expirationError = formatIpcError(err, 'Could not load vocabulary expiration');
        });
      }
      const cleanupVersion = appStore.cleanupChangeVersion;
      void loadSettingsSnapshot().then(({ contextual_formatting_enabled: formatting,
        cleanup_enabled: cleanup, voice_commands_enabled: commands, send_phrase_enabled: send, send_phrase: phrase }) => {
        if (!active) return;
        contextualFormatting = formatting ?? true;
        if (cleanupVersion === appStore.cleanupChangeVersion) appStore.cleanupEnabled = cleanup ?? true;
        voiceCommands = commands ?? false;
        sendOn = send ?? false;
        sendPhrase = phrase ?? DEFAULT_SEND_PHRASE;
        if (settingsBaseline) Object.assign(settingsBaseline, { send_phrase_enabled: send, send_phrase: phrase });
      }).catch(() => {});
    }).then(cleanup => { if (active) unlisten = cleanup; else cleanup(); }).catch(() => {});
    return () => {
      active = false;
      unlisten?.();
    };
  });

  loadSettings();
</script>

<h2 class="settings-h">Text</h2>

<div class="setting-row" data-setting-target="text-cleanup">
  <div><div class="label">Cleanup</div>
    <div class="row-links"><button type="button" class="ui-link" onclick={openStylePage}>Choose a style</button></div></div>
  <Toggle checked={appStore.cleanupEnabled} onchange={handleCleanup} label="Cleanup" bind:error={cleanupError} />
</div>

<div class="setting-row" data-setting-target="text-spacing">
  <div><div class="label">Smart spacing and capitalization</div></div>
  <Toggle checked={contextualFormatting} onchange={handleContextualFormatting} label="Smart spacing and capitalization" bind:error={contextualFormattingError} />
</div>
{#if !isAndroid}
  <div class="setting-row" data-setting-target="text-caps-lock">
    <div><div class="label">Capitals while Caps Lock is on</div></div>
    <Toggle checked={capsLockUppercase} onchange={handleCapsLockUppercase} label="Capitals while Caps Lock is on" bind:error={capsLockUppercaseError} />
  </div>
{/if}

<div class="setting-row voice-commands-row" data-setting-target="text-voice-commands">
  <div>
    <div class="label">Voice commands</div>
  </div>
  <Toggle checked={voiceCommands} onchange={handleVoiceCommands} disabled={voiceCommandsSaving} label="Voice commands" bind:error={voiceCommandsError} />
  <div class="voice-commands-disclosure">
    <Disclosure label="What you can say" id="voice-commands-details" bind:open={voiceCommandsDetailsOpen}>
      <dl class="voice-commands-details">
        <dt>Punctuation</dt><dd>“comma”, “semicolon”, “full stop”, “question mark”, “exclamation mark”. For a period, colon, dash or hyphen, start with add, insert or put: “put a colon”.</dd>
        <dt>Line breaks</dt><dd>“new line”, “next line”, “new paragraph”, “next paragraph”.</dd>
        <dt>Mentions</dt><dd>“at sign maria” becomes @maria. “At the rate” works too.</dd>
        <dt>Take back</dt><dd>“scratch that” or “strike that” removes the latest fragment. “Remove that”, “delete that”, “undo that” and “cancel that” do the same only when set off by punctuation.</dd>
      </dl>
      <ul class="voice-commands-limits">
        <li>English only, with Spoken language set to English, not Auto.</li>
        <li>Cleanup must be on and not set to Off in Style.</li>
        <li>Commands act only on what you are dictating now and never edit text already in another app.</li>
        <li>Snippet and clipboard text, quoted text, and code stay literal.</li>
        <li>Talking about a command without quoting it may still run it.</li>
      </ul>
    </Disclosure>
  </div>
</div>
{#if voiceCommandsMessage}
  <p class="settings-error" role="alert">{voiceCommandsMessage}</p>
{/if}

{#if !isAndroid}
  <div class="setting-row" data-setting-target="text-send-phrase">
    <div>
      <div class="label">Press Enter when I say <InfoTip text="End a dictation with this phrase. Verenu removes it, pastes the rest, and presses Enter once the text shows up in the field you started in. Most terminals do not show Verenu their text, so Enter is not pressed there. Each context group can turn this on or off." label="About the send phrase" /></div>
    </div>
    <div class="send-phrase">
      <input class="ui-input" aria-label="Send phrase" aria-invalid={sendEmpty} aria-describedby={sendEmpty || sendCommon ? 'send-phrase-note' : undefined} value={sendDraft ?? sendPhrase} maxlength={SEND_PHRASE_LIMIT} spellcheck="false" autocomplete="off" dir="auto"
        oninput={(event) => { sendDraft = event.currentTarget.value; }} onblur={saveSendPhrase} onkeydown={(event) => { if (event.key === 'Enter' && !event.isComposing) void saveSendPhrase(); }} />
      <Toggle checked={sendOn} onchange={handleSendOn} label="Press Enter when I say the send phrase" bind:error={sendError} />
    </div>
    {#if sendEmpty}
      <p id="send-phrase-note" class="send-note bad" role="alert">Enter a phrase. “{sendPhrase}” stays until you do.</p>
    {:else if sendCommon}
      <p id="send-phrase-note" class="send-note" role="status">This is a common word. A dictation that happens to end with it would be sent.</p>
    {/if}
  </div>
  {#if sendMessage}<p class="settings-error" role="alert">{sendMessage}</p>{/if}
{/if}

<h3 class="settings-subhead">Vocabulary</h3>
<div class="setting-row" data-setting-target="text-learning">
  <div>
    <div class="label">Auto-learn corrections</div>
    {#if learned.promotions + skipped > 0}
      <div class="desc" data-setting-target="text-learning-activity">{learned.promotions.toLocaleString()} {learned.promotions === 1 ? 'word' : 'words'} learned{#if skipped}, {skipped.toLocaleString()} skipped <InfoTip text={`${learned.low_confidence_rejections.toLocaleString()} because Verenu was not sure it was a correction. ${learned.anchor_misses.toLocaleString()} because the corrected text could not be found again.`} label="About skipped corrections" />{/if}</div>
    {/if}
  </div>
  <Toggle checked={autoLearn} onchange={handleAutoLearn} label="Auto-learn corrections" bind:error={autoLearnError} />
</div>

<div class="setting-row" data-setting-target="text-vocabulary-expiration">
  <div>
    <div class="label">Delete unused words <InfoTip text="The wait starts when you turn this on. A word stays if its spelling or a correction of it appears in a dictation. Snippets are never deleted. This setting and the deletions sync to paired devices. Recorded activity is kept if you turn this off." label="About Delete unused vocabulary" /></div>
    {#if expirationLoadState === 'ready' && expiration.days !== null && expiration.paused_for_sync}
      <div class="desc">Paused until all paired devices support vocabulary activity tracking and complete a sync.</div>
    {/if}
  </div>
  {#if expirationLoadState === 'ready'}
    <CompactSelect value={expiration.days === null ? 'off' : String(expiration.days)} options={expirationOptions} label="Delete unused vocabulary after" onchange={changeExpiration} openAbove />
  {:else}
    <span class="desc" role="status">{expirationLoadState === 'loading' ? 'Loading…' : 'Unavailable'}</span>
  {/if}
  {#if expirationLoadState === 'ready' && expiration.deleted.length}
    <div class="deleted-words">
      <Disclosure label={`${expiration.deleted.length} deleted`} id="deleted-vocabulary" bind:open={deletedOpen}>
        <div class="expiration-list scroll-styled scroll-thumb-elev">
          {#each expiration.deleted as item (item.request_id)}
            <div class="expiration-item"><span>{item.term} <span class="desc">· {item.deleted_at.slice(0, 10)}</span></span><button class="btn-ghost btn-compact" disabled={expirationSaving} onclick={() => restoreVocabulary(item.request_id)}>Restore</button></div>
          {/each}
        </div>
      </Disclosure>
    </div>
  {/if}
</div>
{#if expirationLoadState === 'ready' && expiration.reviews.length}
  <div class="setting-row">
    <div>
      <div class="label">Vocabulary to review</div>
      <div class="desc">Another device changed these words. Restoring keeps the saved copy until you discard it.</div>
      {#if expirationNotice}<p role="status">{expirationNotice}</p>{/if}
      {#each expiration.reviews as item (`${item.context_uuid}:${item.dictionary_uuid}`)}
        <div class="expiration-item"><span>{item.term} <span class="desc">· {item.context_name ?? 'Context unavailable'} · {item.reason === 'offline_deletion' ? 'Changed after deletion' : item.reason === 'correction_conflict' ? 'Conflicting correction' : 'Changes from before the update'}</span></span><button class="btn-ghost btn-compact" disabled={expirationSaving || item.candidates.length > 0} onclick={() => acknowledgeReview(item.context_uuid, item.dictionary_uuid)}>Mark reviewed</button></div>
        {#each item.candidates as candidate (`${candidate.kind}:${candidate.row_uuid}:${candidate.origin}:${candidate.origin_seq}`)}
          <div class="expiration-item"><span class="desc">{candidate.kind === 'dictionary' ? `Saved vocabulary: ${candidate.value.term ?? item.term} · confidence ${candidate.value.replacement_confidence ?? 'default'}` : `Saved correction: ${candidate.value.mistake ?? ''} · ${candidate.value.correction_count ?? 0} corrections · confidence ${candidate.value.confidence_tier ?? 'low'}`}</span><span><button class="btn-ghost btn-compact" disabled={expirationSaving} onclick={() => restoreReviewCandidate(item.context_uuid, candidate)}>Restore</button><button class="btn-ghost btn-compact" disabled={expirationSaving} onclick={() => discardReviewCandidate(candidate)}>Discard</button></span></div>
        {/each}
      {/each}
    </div>
  </div>
{/if}
{#if expirationError}<p class="settings-error" role="alert">{expirationError}</p>{/if}

{#if confirmCleanupOff}
  <ConfirmDialog
    title="Turn Cleanup off?"
    body="Verenu will type exactly what it hears. That is faster, but tone, formatting, and the Style settings stop having any effect. You can turn this back on anytime."
    confirmLabel="Turn off"
    oncancel={() => (confirmCleanupOff = false)}
    onconfirm={confirmCleanupOffAction}
  />
{/if}

<style>
  .expiration-item { display: flex; align-items: center; justify-content: space-between; gap: 16px; margin-top: 8px; }
  .expiration-list { max-height: 240px; margin-top: 4px; padding-right: 4px; overflow-y: auto; }
  .setting-row.voice-commands-row { row-gap: 0; }
  .send-phrase { display: flex; align-items: center; gap: var(--s-3); }
  .send-phrase input { width: 180px; min-width: 0; }
  .send-note { grid-column: 1 / -1; margin: 0; color: var(--ink-mute); font-size: var(--fs-small); }
  .send-note.bad { color: var(--danger); }
  .deleted-words { grid-column: 1 / -1; }
  .voice-commands-disclosure { grid-column: 1 / -1; margin-top: 6px; }
  .voice-commands-details {
    margin: 6px 0 0; padding: 12px 14px; border-radius: var(--r-md);
    background: color-mix(in srgb, var(--paper) 55%, var(--bg-elev));
    font-size: 12px; line-height: 1.5; color: var(--ink-soft);
    display: grid; grid-template-columns: max-content 1fr; gap: 6px 14px;
  }
  .voice-commands-details dt { color: var(--ink); font-weight: 500; }
  .voice-commands-details dd { margin: 0; }
  .voice-commands-limits {
    margin: 8px 0 0; padding: 0 0 0 28px; font-size: 12px; line-height: 1.5; color: var(--ink-mute);
  }
  @container settings-panel (max-width: 520px) {
    .voice-commands-details { grid-template-columns: 1fr; gap: 0; }
    .voice-commands-details dd { margin-bottom: 8px; }
  }
</style>
