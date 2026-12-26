<script lang="ts">
  import { onMount } from 'svelte';
  import { fade, slide } from 'svelte/transition';
  import { motionMs } from '../../motion';
  import { invoke, listen } from '../../tauri';
  import { isAndroid, isMac } from '../../platform';
  import { classifyIpcError, fixLabelForKind, formatIpcError, settingsSectionForKind, severityForKind, type ErrorKind } from '../../errors';
  import { openSetupSettings } from '../../settingsNavigation';
  import Callout from '../../components/Callout.svelte';
  import { hotkeyCodes, hotkeyLabels, hotkeyWatchCodes, matchesHotkey } from '../../hotkey.svelte';
  import ShortcutRecovery from '../../components/ShortcutRecovery.svelte';
  import { desktopShortcut } from '../../shortcutStatus.svelte';
  import SpeechModelCard from '../SpeechModelCard.svelte';
  import type { TryItReadiness } from '../tryItReadiness';

  let {
    readiness,
    providerName,
    languageProblem,
    succeeded = $bindable(false),
    saveError = '',
    onRetrySave,
    onAddKey,
    onUseOnDevice,
    onChooseProvider,
    onChangeLanguage,
    onReviewModels,
  }: {
    readiness: TryItReadiness;
    providerName: string;
    /** Shown when the speech model does not understand the chosen language. */
    languageProblem: string;
    /** True once a test dictation produced text. */
    succeeded?: boolean;
    /** Why the choices made in setup could not be saved for the test. */
    saveError?: string;
    onRetrySave: () => void;
    onAddKey: () => void;
    /** Absent when this device cannot run speech models. */
    onUseOnDevice?: () => void;
    onChooseProvider: () => void;
    onChangeLanguage: () => void;
    onReviewModels: () => void;
  } = $props();

  const canTry = $derived(readiness.kind === 'ready' && !saveError);

  const keyLabels = $derived(hotkeyLabels());
  const shortcutUnavailable = $derived(!isAndroid && desktopShortcut('dictation')?.active === null);
  const watchCodes = $derived(hotkeyWatchCodes());

  let sampleText = $state('');
  let errorMessage = $state('');
  let errorKind = $state<ErrorKind>('unknown');
  let textareaEl = $state<HTMLTextAreaElement | null>(null);
  let localRecording = false;
  let localStartInFlight = false;
  let stopWhenStarted = false;
  let heldSince = 0;
  let tapHintTimer: number | undefined;
  // Set for the second half of a double-tap, and when the window lost focus mid-hold.
  let ignoreShortHold = false;
  // Matches the shortest recording the pipeline accepts (MIN_RECORDING_MS).
  const MIN_HOLD_MS = 700;
  // Longer than the double-tap window, so a double-tap never sees the hint.
  const TAP_HINT_DELAY_MS = 500;
  let pressedHotkeyCodes = new Set<string>();
  let destroyed = false;

  let status = $derived(sampleText.trim().length > 0 ? 'success' : 'waiting');
  const errorTitle = $derived(
    ['no-speech', 'nothing-transcribed'].includes(errorKind)
      ? "We didn't hear any speech"
      : errorKind === 'too-short' ? 'Hold a little longer' : errorKind === 'too-quiet' ? 'The microphone was too quiet' : 'That recording did not go through',
  );
  const errorDetail = $derived(errorMessage);
  const fixSection = $derived(settingsSectionForKind(errorKind));
  const fixLabel = $derived(fixLabelForKind(errorKind));

  function showRecordingError(err: unknown) {
    errorKind = classifyIpcError(err).kind;
    errorMessage = formatIpcError(err);
  }

  function showTapHint() {
    showRecordingError('Recording too short');
  }

  function cancelTapHint() {
    const waiting = tapHintTimer !== undefined;
    window.clearTimeout(tapHintTimer);
    tapHintTimer = undefined;
    return waiting;
  }

  function showTapHintSoon() {
    cancelTapHint();
    if (ignoreShortHold) return;
    tapHintTimer = window.setTimeout(() => {
      tapHintTimer = undefined;
      if (!destroyed && canTry) showTapHint();
    }, TAP_HINT_DELAY_MS);
  }

  function tryItFieldFocused() {
    return typeof document !== 'undefined' && document.activeElement === textareaEl;
  }

  function isSetupTryChord() {
    return matchesHotkey(pressedHotkeyCodes);
  }

  async function startLocalRecording() {
    if (!canTry || localRecording || localStartInFlight || destroyed) return;
    localStartInFlight = true;
    stopWhenStarted = false;
    errorMessage = '';
    try {
      await invoke('start_setup_try_recording');
      if (destroyed) {
        void invoke('stop_setup_try_recording');
        return;
      }
      localRecording = true;
      if (stopWhenStarted) void stopLocalRecording();
    } catch (err) {
      if (!destroyed && classifyIpcError(err).kind !== 'already-recording') {
        showRecordingError(err);
      }
    } finally {
      localStartInFlight = false;
    }
  }

  async function stopLocalRecording() {
    if ((localRecording || localStartInFlight) && performance.now() - heldSince < MIN_HOLD_MS) showTapHintSoon();
    // Keys released while the microphone was still opening.
    if (localStartInFlight && !localRecording) stopWhenStarted = true;
    if (!localRecording) return;
    localRecording = false;
    try {
      await invoke('stop_setup_try_recording');
    } catch (err) {
      showRecordingError(err);
    }
  }

  function handleSetupTryKeydown(event: KeyboardEvent) {
    if (isMac || !tryItFieldFocused() || !watchCodes.has(event.code)) return;
    pressedHotkeyCodes.add(event.code);
    if (!isSetupTryChord()) return;
    event.preventDefault();
    event.stopPropagation();
    if (!event.repeat) {
      heldSince = performance.now();
      ignoreShortHold = cancelTapHint();
    }
    void startLocalRecording();
  }

  function handleSetupTryKeyup(event: KeyboardEvent) {
    if (isMac || !watchCodes.has(event.code)) return;
    const wasChord = isSetupTryChord();
    pressedHotkeyCodes.delete(event.code);
    if (!wasChord) return;
    event.preventDefault();
    event.stopPropagation();
    void stopLocalRecording();
  }

  $effect(() => {
    if (canTry) textareaEl?.focus();
  });

  onMount(() => {
    let unlistenTranscribed: (() => void) | undefined;
    let unlistenError: (() => void) | undefined;
    let unlistenTap: (() => void) | undefined;

    listen<string>('verenu:transcribed', (ev) => {
      if (destroyed) return;
      cancelTapHint();
      errorMessage = '';
      if (ev.payload) {
        succeeded = true;
        if (isAndroid) {
          const payload = ev.payload;
          setTimeout(() => {
            if (!destroyed && sampleText.trim().length === 0) sampleText = payload;
          }, 1500);
        } else {
          sampleText = ev.payload;
        }
      }
    }).then((unsub) => {
      if (destroyed) unsub();
      else unlistenTranscribed = unsub;
    });

    listen<string>('verenu:error', (ev) => {
      // Without a working engine the panel above already says what is missing.
      if (destroyed || !canTry) return;
      // Android has no shortcut to hold or double-tap, so nothing to wait for.
      if (!isAndroid && classifyIpcError(ev.payload).kind === 'too-short') showTapHintSoon();
      else showRecordingError(ev.payload);
    }).then((unsub) => {
      if (destroyed) unsub();
      else unlistenError = unsub;
    });

    // The shortcut also reaches Verenu system-wide, where a tap records nothing.
    listen('verenu:tap-hint', () => {
      if (!destroyed && canTry) showTapHint();
    }).then((unsub) => {
      if (destroyed) unsub();
      else unlistenTap = unsub;
    });

    function handleBlur() {
      if (localRecording || localStartInFlight) ignoreShortHold = true;
      void stopLocalRecording();
      pressedHotkeyCodes.clear();
    }

    window.addEventListener('keydown', handleSetupTryKeydown, { capture: true });
    window.addEventListener('keyup', handleSetupTryKeyup, { capture: true });
    window.addEventListener('blur', handleBlur);

    return () => {
      destroyed = true;
      cancelTapHint();
      if (localRecording || localStartInFlight) void invoke('stop_setup_try_recording');
      unlistenTranscribed?.();
      unlistenError?.();
      unlistenTap?.();
      window.removeEventListener('keydown', handleSetupTryKeydown, { capture: true });
      window.removeEventListener('keyup', handleSetupTryKeyup, { capture: true });
      window.removeEventListener('blur', handleBlur);
      pressedHotkeyCodes.clear();
    };
  });

  const feedbackIn = () => ({ duration: motionMs(260), delay: motionMs(140) });
  const feedbackOut = () => ({ duration: motionMs(140) });

  function reset() {
    sampleText = '';
    errorMessage = '';
    pressedHotkeyCodes.clear();
    textareaEl?.focus();
  }
</script>

<div class="step">
  {#if saveError}
    <Callout severity="error" title="Your choices could not be saved" action={{ label: 'Save choices', onclick: onRetrySave }}>{saveError}</Callout>
  {:else if readiness.kind === 'checking'}
    <p class="tryit-hint" role="status">Checking your speech model…</p>
  {:else if readiness.kind === 'needs-key' || readiness.kind === 'key-rejected'}
    <Callout
      class="tryit-blocked"
      severity="warning"
      title={readiness.kind === 'needs-key' ? 'Add a key first' : `${providerName} rejected your key`}
      action={{ label: readiness.kind === 'needs-key' ? 'Add API key' : 'Replace API key', onclick: onAddKey }}
      secondaryAction={onUseOnDevice ? { label: 'Use on-device model', onclick: onUseOnDevice } : undefined}
    >{readiness.kind === 'needs-key'
        ? `${providerName} turns your speech into text, and it needs an API key.`
        : 'Dictation will not work until you replace it.'}</Callout>
  {:else if readiness.kind === 'unsupported-language'}
    <Callout
      class="tryit-blocked"
      severity="warning"
      title="This model does not know your language"
      action={{ label: 'Change language', onclick: onChangeLanguage }}
      secondaryAction={{ label: 'Use a cloud provider', onclick: onChooseProvider }}
    >{languageProblem}</Callout>
  {:else if readiness.kind === 'needs-model'}
    <Callout
      class="tryit-blocked"
      severity="warning"
      title="Choose a speech model first"
      action={{ label: 'Review models', onclick: onReviewModels }}
    >The selected model cannot turn speech into text.</Callout>
  {:else if readiness.kind !== 'ready'}
    <div class="tryit-model">
      <SpeechModelCard modelId={readiness.modelId} />
      <p class="tryit-hint">
        {#if readiness.kind === 'downloading'}
          You can try it here as soon as this finishes. The download continues if you go on.
        {:else}
          Dictation needs this model.
          <button class="tryit-link ui-focus-ring" type="button" onclick={onChooseProvider}>Use a cloud provider instead</button>
        {/if}
      </p>
    </div>
  {:else}
  <ShortcutRecovery />
  <div class="tryit-callout">
    {#if isAndroid}
      <p><strong>1.</strong> Tap the box below &nbsp; <strong>2.</strong> Tap the pill above your keyboard and talk &nbsp; <strong>3.</strong> Tap Stop</p>
    {:else if shortcutUnavailable}
      <p>Configure the desktop shortcut, or skip this test and finish setup.</p>
    {:else}
      {#each keyLabels as k, i}
        {#if i > 0}<span>+</span>{/if}<kbd>{k}</kbd>
      {/each}
      <p><strong>1.</strong> Hold the keys &nbsp; <strong>2.</strong> Say something &nbsp; <strong>3.</strong> Let go</p>
    {/if}
    {#if isMac && hotkeyCodes()[0] === 'F5'}
      <p class="tryit-note">Nothing happening? F5 may be opening macOS Dictation. Turn it off in System Settings → Keyboard → Dictation, or hold Fn with F5.</p>
    {/if}
  </div>

  <textarea
    class="tryit-field"
    class:filled={status === 'success'}
    bind:value={sampleText}
    bind:this={textareaEl}
    placeholder={isAndroid ? 'Tap here first' : shortcutUnavailable ? 'Shortcut recording is unavailable on this desktop.' : 'Your words will appear here'}
    rows="3"
  ></textarea>

  {#if errorMessage}
    <div class="tryit-error" in:slide={feedbackIn()} out:fade={feedbackOut()}>
      <Callout
        severity={severityForKind(errorKind)}
        role="alert"
        title={errorTitle}
        action={{ label: 'Try again', onclick: reset }}
        secondaryAction={fixSection && fixLabel ? { label: fixLabel, onclick: () => openSetupSettings(fixSection) } : undefined}
      >{errorDetail}</Callout>
    </div>
  {:else if status === 'success'}
    <div class="tryit-feedback tryit-success" role="status" in:slide={feedbackIn()} out:fade={feedbackOut()}>
      <span class="feedback-icon" aria-hidden="true">
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path class="check-draw" d="m8 12 2.6 2.6L16.5 9" pathLength="1"/></svg>
      </span>
      <span class="feedback-copy">
        <strong>It works</strong>
        <span>Do the same in any app where you can type.</span>
      </span>
      <button class="btn-ghost btn-compact tryit-reset" onclick={reset}>Try again</button>
    </div>
  {:else}
    <p class="tryit-hint" in:fade={{ duration: motionMs(180), delay: motionMs(140) }} out:fade={feedbackOut()}>Not sure what to say? Try "Hello, this is my first dictation."</p>
  {/if}
  {/if}
</div>

<style>
  .tryit-callout {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    background: var(--paper-2);
    border: 1px solid var(--line);
    border-radius: var(--r-md);
    padding: 14px 16px;
  }

  .tryit-callout span { color: var(--ink-faint); padding: 0 3px; }

  .tryit-callout p {
    margin: 0 0 0 4px;
    font-size: 13px;
    color: var(--ink-soft);
    flex-basis: 100%;
  }

  .tryit-callout p strong { color: var(--accent-ink); font-weight: 650; }

  .tryit-callout .tryit-note {
    margin-top: 6px;
    font-size: 11.5px;
    line-height: 1.5;
    color: var(--ink-mute);
  }

  .tryit-field {
    width: 100%;
    resize: none;
    border: 1.5px solid var(--line-strong);
    border-radius: var(--r-sm);
    background: var(--bg-elev);
    color: var(--ink);
    font-family: var(--sans);
    font-size: 13.5px;
    line-height: 1.5;
    padding: 12px 14px;
    outline: none;
    transition: border-color 0.45s var(--ui-ease-out), background 0.45s var(--ui-ease-out), box-shadow 0.45s var(--ui-ease-out);
  }

  .tryit-field:focus { border-color: var(--line-strong); }
  .tryit-field.filled {
    border-color: var(--success-line);
    background: var(--success-bg);
    animation: tryit-glow 0.9s var(--ui-ease-out);
  }

  @keyframes tryit-glow {
    0% { box-shadow: 0 0 0 0 color-mix(in srgb, var(--success) 40%, transparent); }
    100% { box-shadow: 0 0 0 9px transparent; }
  }

  .check-draw {
    stroke-dasharray: 1;
    stroke-dashoffset: 0;
    animation: tryit-check 0.45s 0.3s var(--ui-ease-out) backwards;
  }

  @keyframes tryit-check { from { stroke-dashoffset: 1; } }

  @media (prefers-reduced-motion: reduce) {
    .tryit-field.filled, .check-draw { animation: none; }
  }

  .tryit-hint { font-size: 12.5px; line-height: 1.5; color: var(--ink-mute); margin: 0; }

  .tryit-model { display: flex; flex-direction: column; gap: 12px; }

  .tryit-link {
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent-ink);
    font: inherit;
    text-decoration: underline;
    text-underline-offset: 2px;
    cursor: pointer;
  }

  .tryit-feedback {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 12px;
    border-radius: var(--r-sm);
  }

  .tryit-success {
    border: 1px solid var(--success-line);
    background: var(--success-bg);
  }

  .feedback-icon { display: flex; flex-shrink: 0; }
  .tryit-success .feedback-icon { color: var(--success); }

  .feedback-copy {
    display: flex;
    flex: 1;
    min-width: 0;
    flex-direction: column;
    gap: 2px;
    text-align: left;
  }
  .feedback-copy strong { color: var(--ink-strong); font-size: 12px; font-weight: 650; }
  .feedback-copy > span { color: var(--ink-mute); font-size: 11.5px; line-height: 1.4; }

  .tryit-reset {
    margin-left: auto;
    flex-shrink: 0;
  }

  @media (max-width: 680px) {
    .tryit-feedback { align-items: flex-start; }
  }
</style>
