<script lang="ts">
  import { formatIpcError } from '../../errors';
  import { onDestroy, onMount } from 'svelte';
  import { listenForSyncCompletion } from '../../syncStore.svelte';
  import { emit, invoke, listen } from '../../tauri';
  import { fly, fade } from 'svelte/transition';
  import { expoOut } from 'svelte/easing';
  import { isAndroid, isLinux, isMac, isWindows, formatKeyLabel, defaultHotkey } from '../../platform';
  import Toggle from '../Toggle.svelte';
  import CompactSelect from '../CompactSelect.svelte';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import Dropdown from '../Dropdown.svelte';
  import Keycaps from '../Keycaps.svelte';
  import DictationProblems from './DictationProblems.svelte';
  import MicrophonePicker from './MicrophonePicker.svelte';
  import InfoTip from '../InfoTip.svelte';
  import { appStore } from '../../stores';
  import {
    loadSettingsSnapshot,
    saveSettingIfUnchanged,
    type SettingsSnapshot,
    type SettingsValueMap,
    type WritableSettingKey,
    ANDROID_PILL_POSITION_OPTIONS,
    ANDROID_PILL_SCREEN_POSITION_OPTIONS,
    DEFAULT_ANDROID_PILL_POSITION,
    DEFAULT_ANDROID_PILL_DOCK_POSITION,
    type AndroidPillPosition,
    type AndroidPillScreenPosition,
    type AppearanceMode,
  } from '../../settings';
  import { MOTION_MS, MOTION_PX, motionMs, motionPx, animateWidth } from '../../motion';
  import {
    getTranscriptionLanguageLabel,
    transcriptionLanguages,
    type TranscriptionLanguageCode,
  } from '../../transcriptionLanguages';
  import { getLanguageSupport } from '../../transcriptionLanguageSupport';
  import { transcriptionModelStore } from '../../transcriptionModelStore.svelte';
  import { modelDisplayLabel, splitModelId } from './models';
  import QuickAppearance from './QuickAppearance.svelte';
  import { themeEditor } from '../../themeEditor.svelte';
  import { desktopShortcut } from '../../shortcutStatus.svelte';
  import DesktopShortcutStatus from './DesktopShortcutStatus.svelte';
  import { HotkeyCapture } from '../../hotkeyCapture';
  import { loadHotkey } from '../../hotkey.svelte';

  let selectedLanguage = $state<TranscriptionLanguageCode>('en');
  let settingsBaseline: SettingsSnapshot | null = null;

  async function saveGeneralSetting<K extends WritableSettingKey>(key: K, value: SettingsValueMap[K]) {
    const baseline = settingsBaseline;
    if (!baseline) throw new Error('Settings are still loading.');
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

  async function saveGeneralNative(key: 'hotkey' | 'autostart_enabled', command: string, args: Record<string, unknown>, value: unknown) {
    const baseline = settingsBaseline;
    if (!baseline) throw new Error('Settings are still loading.');
    try {
      await invoke(command, { ...args, expected: baseline[key] ?? null });
      Object.assign(baseline, { [key]: value });
    } catch (error) {
      if (String(error).includes('Settings changed while you were editing')) {
        window.dispatchEvent(new CustomEvent('verenu:agent-settings-changed', { detail: [key] }));
      }
      throw error;
    }
  }
  let languageDropdownOpen = $state(false);
  let languageTouched = false;
  let initialLanguageLoaded = $state(false);
  let selectedMic = $state('');
  let micMuteButtonDictation = $state(false);
  let micMuteButtonDictationError = $state(false);

  async function handleMicMuteButtonDictation(value: boolean) {
    micMuteButtonDictation = value;
    try {
      await saveGeneralSetting('mic_mute_button_dictation', value);
    } catch (err) {
      micMuteButtonDictation = !value;
      micMuteButtonDictationError = true;
      console.error('save mic_mute_button_dictation failed:', err);
    }
  }
  let pillPosition = $state<AndroidPillPosition>(DEFAULT_ANDROID_PILL_POSITION);
  let pillDockPosition = $state<AndroidPillScreenPosition>(DEFAULT_ANDROID_PILL_DOCK_POSITION);
  let coverKeyboardMic = $state(true);
  let coverKeyboardMicError = $state(false);
  let hidePillOffline = $state(true);
  let hidePillOfflineError = $state(false);

  async function handleHidePillOffline(value: boolean) {
    hidePillOffline = value;
    try {
      await saveGeneralSetting('android_pill_hide_offline', value);
    } catch (err) {
      hidePillOffline = !value;
      hidePillOfflineError = true;
      console.error('save android_pill_hide_offline failed:', err);
    }
  }

  async function handleCoverKeyboardMic(value: boolean) {
    coverKeyboardMic = value;
    try {
      await saveGeneralSetting('android_pill_cover_keyboard_mic', value);
    } catch (err) {
      coverKeyboardMic = !value;
      coverKeyboardMicError = true;
      console.error('save android_pill_cover_keyboard_mic failed:', err);
    }
  }
  const pillPositionOptions = ANDROID_PILL_POSITION_OPTIONS.map(({ id, label }) => ({ value: id, label }));
  const pillDockOptions = ANDROID_PILL_SCREEN_POSITION_OPTIONS.map(({ id, label }) => ({ value: id, label }));
  let autostart = $state(false);
  let legacyFeaturesError = $state('');
  let hotkey = $state(defaultHotkey);
  type CaptureTarget = 'dictation' | 'cancel' | 'handsfree';
  let captureTarget = $state<CaptureTarget>('dictation');
  let controlKeys = $state({ cancel: 'Escape', handsfree: 'Space' });
  const secondaryControls = [
    { id: 'cancel', target: 'general-cancel-key', label: 'Cancel dictation', description: 'One key that throws away what you just said.' },
    { id: 'handsfree', target: 'general-handsfree-key', label: 'Switch to hands-free', description: 'Press while holding the hotkey to keep recording after you let go.' },
  ] as const;
  let recordingHotkey = $state(false);
  let capturedKeys = $state<string[]>([]);
  const copyShortcut = $derived(
    isLinux && desktopShortcut('copy') ? desktopShortcut('copy')?.active?.split('+').map((key) => key.trim()) ?? [] : isMac ? ['⌥', '⌘', 'C'] : ['Ctrl', 'Alt', 'C'],
  );
  let hotkeyError = $state('');
  const hotkeyRules = isMac ? 'Use modifiers with one key, or a function key on its own.'
    : isLinux ? 'Use modifiers with one key, a function key on its own, or modifiers only.'
    : 'Use one key or several keys together.';
  const capture = new HotkeyCapture();
  let feedbackTimer: ReturnType<typeof setTimeout> | undefined;
  let destroyed = false;
  let hotkeyState = $state<'idle' | 'armed' | 'first' | 'saving' | 'success' | 'error'>('idle');
  const HOTKEY_SUCCESS_MS = 700;
  const HOTKEY_ERROR_MS   = 900;
  const LANGUAGE_MENU_ID = 'spoken-language-menu';
  let keybindEl: HTMLElement | null = $state(null);
  let capturedWidth = 0;

  const readableMac: Record<string, string> = {
    MetaLeft: 'Cmd',
    MetaRight: 'Cmd',
    ControlLeft: 'Ctrl',
    ControlRight: 'Ctrl',
    AltLeft: 'Option',
    AltRight: 'Option',
    ShiftLeft: 'Shift',
    ShiftRight: 'Shift',
    Fn: 'Fn',
  };

  function formatHotkeyBadgeLabel(code: string): string {
    if (isMac && readableMac[code]) {
      return readableMac[code];
    }
    return formatKeyLabel(code);
  }

  function hotkeyKeys(hk: string[]): string[] {
    return hk.filter(Boolean).map(formatHotkeyBadgeLabel);
  }

  const dictationButton = $derived.by((): string | string[] => {
    if (recordingHotkey && captureTarget === 'dictation') return capturedKeys.length ? hotkeyKeys(capturedKeys) : 'Hold your shortcut…';
    if (hotkeyState === 'saving' && captureTarget === 'dictation') return 'Saving…';
    if (!isLinux || isAndroid || !desktopShortcut('dictation')) return hotkeyKeys(hotkey);
    return desktopShortcut('dictation')?.active?.split('+').map((key) => key.trim()) ?? 'Unavailable';
  });
  const buttonText = $derived(dictationButton.toString());

  $effect.pre(() => {
    void buttonText;
    if (keybindEl) capturedWidth = keybindEl.getBoundingClientRect().width;
  });

  $effect(() => {
    void buttonText;
    if (!keybindEl || capturedWidth === 0) return;
    const el = keybindEl;
    const prevW = capturedWidth;
    el.style.transition = 'none';
    el.style.width = 'max-content';
    const newW = Math.ceil(el.getBoundingClientRect().width);
    el.style.width = `${prevW}px`;
    void el.offsetWidth;
    el.style.transition = '';
    el.style.width = `${newW}px`;
  });

  function applyPillPlacement(position: AndroidPillPosition | null, dock: AndroidPillScreenPosition | null) {
    pillPosition = ANDROID_PILL_POSITION_OPTIONS.some((o) => o.id === position)
      ? (position as AndroidPillPosition)
      : DEFAULT_ANDROID_PILL_POSITION;
    pillDockPosition = ANDROID_PILL_SCREEN_POSITION_OPTIONS.some((o) => o.id === dock)
      ? (dock as AndroidPillScreenPosition)
      : DEFAULT_ANDROID_PILL_DOCK_POSITION;
  }

  async function refreshPillPlacement() {
    if (!isAndroid) return;
    try {
      const [position, dock] = await Promise.all([
        invoke<AndroidPillPosition | null>('get_setting', { key: 'android_pill_position' }),
        invoke<AndroidPillScreenPosition | null>('get_setting', { key: 'android_pill_dock_position' }),
      ]);
      if (!destroyed) applyPillPlacement(position, dock);
    } catch (err) {
      console.error('refreshPillPlacement failed:', err);
    }
  }

  async function loadSettings() {
    const appearanceVersion = appStore.appearanceChangeVersion;
    const legacyVersion = appStore.legacyFeaturesChangeVersion;
    const [snapshotResult] = await Promise.allSettled([
      loadSettingsSnapshot().then(settings => { settingsBaseline = settings; return settings; }),
    ]);
    const settings = snapshotResult.status === 'fulfilled' ? snapshotResult.value : null;

    autostart = settings?.autostart_enabled ?? false;

    const hk = settings?.hotkey;
    if (hk && hk.length > 0 && hk.some(Boolean)) hotkey = hk.filter(Boolean);
    controlKeys = {
      cancel: settings?.linux_cancel_key ?? 'Escape',
      handsfree: settings?.linux_handsfree_key ?? 'Space',
    };

    const appearance = settings?.appearance_mode;
    if (appearanceVersion === appStore.appearanceChangeVersion && !themeEditor.open && (appearance === 'system' || appearance === 'light' || appearance === 'dark' || appearance === 'omarchy' || appearance === 'custom')) {
      appStore.appearanceMode = appearance;
    }

    const language = settings?.transcription_language;
    if (!languageTouched && language && transcriptionLanguages.some((option) => option.code === language)) {
      selectedLanguage = language;
    }
    initialLanguageLoaded = true;

    selectedMic = settings?.microphone_device ?? '';
    micMuteButtonDictation = settings?.mic_mute_button_dictation ?? false;
    if (legacyVersion === appStore.legacyFeaturesChangeVersion) appStore.legacyFeaturesEnabled = settings?.legacy_features_enabled ?? false;
    applyPillPlacement(
      (settings?.android_pill_position ?? null) as AndroidPillPosition | null,
      (settings?.android_pill_dock_position ?? null) as AndroidPillScreenPosition | null,
    );

    coverKeyboardMic = settings?.android_pill_cover_keyboard_mic ?? true;
    hidePillOffline = settings?.android_pill_hide_offline ?? true;

    if (snapshotResult.status === 'rejected') console.error('GeneralSection: settings snapshot failed:', snapshotResult.reason);
  }

  /** The list is taller than a small window has left below the row, so scroll the page to fit it. */
  function keepInView(menu: HTMLElement) {
    requestAnimationFrame(() => menu.scrollIntoView({ block: 'nearest' }));
  }

  async function savePillPosition(position: AndroidPillPosition) {
    pillPosition = position;
    try {
      await saveGeneralSetting('android_pill_position', position);
    } catch (err) {
      console.error('savePillPosition failed:', err);
      void refreshPillPlacement();
    }
  }

  async function savePillDockPosition(position: AndroidPillScreenPosition) {
    pillDockPosition = position;
    try {
      await saveGeneralSetting('android_pill_dock_position', position);
    } catch (err) {
      console.error('savePillDockPosition failed:', err);
      void refreshPillPlacement();
    }
  }

  async function saveMic(name: string) {
    selectedMic = name;
    try {
      await saveGeneralSetting('microphone_device', name || null);
    } catch (err) {
      console.error('saveMic failed:', err);
    }
  }

  async function saveLanguage(code: TranscriptionLanguageCode) {
    languageTouched = true;
    selectedLanguage = code;
    languageDropdownOpen = false;
    try {
      await saveGeneralSetting('transcription_language', code);
    } catch (err) {
      console.error('save transcription_language failed:', err);
    }
  }

  const languageScope = $derived.by(() => {
    const parsed = splitModelId(transcriptionModelStore.defaultModel);
    return parsed ? getLanguageSupport(parsed.provider, parsed.model) : 'all';
  });
  const visibleLanguages = $derived(
    languageScope === 'all'
      ? transcriptionLanguages
      : transcriptionLanguages.filter((language) => languageScope.includes(language.code)),
  );
  const languageScopeNote = $derived.by(() => {
    if (languageScope === 'all') return '';
    const parsed = splitModelId(transcriptionModelStore.defaultModel);
    const modelName = parsed ? modelDisplayLabel(parsed.provider, parsed.model) : 'this model';
    const count = visibleLanguages.length;
    return ` ${modelName} knows ${count} ${count === 1 ? 'language' : 'languages'}.`;
  });

  $effect(() => {
    if (!initialLanguageLoaded) return;
    if (languageScope === 'all') return;
    if (visibleLanguages.some((language) => language.code === selectedLanguage)) return;
    const fallback = visibleLanguages.some((language) => language.code === 'en')
      ? 'en'
      : visibleLanguages[0]?.code;
    if (fallback) {
      saveLanguage(fallback).catch((err) => console.error('auto-correct transcription_language failed:', err));
    }
  });

  let autostartError = $state(false);

  async function handleAutostart(value: boolean) {
    autostart = value;
    try {
      await saveGeneralNative('autostart_enabled', 'set_autostart_if_unchanged', { enabled: value }, value);
    } catch (err) {
      autostart = !value;
      autostartError = true;
      console.error('set_autostart failed:', err);
      void emit('verenu:error', formatIpcError(err, 'Could not change whether Verenu starts on boot'));
    }
  }

  let legacyFeaturesToggleError = $state(false);

  async function applyLegacyFeatures(value: boolean) {
    const version = ++appStore.legacyFeaturesChangeVersion;
    legacyFeaturesError = '';
    appStore.legacyFeaturesEnabled = value;
    try {
      await saveGeneralSetting('legacy_features_enabled', value);
      const refreshVersion = ++appStore.legacyFeaturesChangeVersion;
      const persisted = await invoke<boolean | null>('get_setting', { key: 'legacy_features_enabled' });
      if (refreshVersion === appStore.legacyFeaturesChangeVersion) appStore.legacyFeaturesEnabled = persisted ?? false;
    } catch (err) {
      if (version === appStore.legacyFeaturesChangeVersion) appStore.legacyFeaturesEnabled = !value;
      legacyFeaturesError = 'Could not save Legacy pages. Your change was reverted.';
      legacyFeaturesToggleError = true;
      console.error('save legacy_features_enabled failed:', err);
    }
  }

  let confirmLegacyOn = $state(false);

  function handleLegacyFeatures(value: boolean) {
    if (value) {
      confirmLegacyOn = true;
      return;
    }
    applyLegacyFeatures(false);
  }

  async function confirmLegacyOnAction() {
    confirmLegacyOn = false;
    await applyLegacyFeatures(true);
  }

  async function startRecordingHotkey(e: MouseEvent | KeyboardEvent, target: CaptureTarget = 'dictation') {
    e.stopPropagation();
    if (recordingHotkey || hotkeyState === 'saving') return;
    clearTimeout(feedbackTimer);
    captureTarget = target;
    hotkeyError = '';
    capture.reset();
    hotkeyState = 'saving';
    try {
      await invoke('set_hotkey_capture', { active: true });
      if (destroyed) {
        await invoke('set_hotkey_capture', { active: false });
        return;
      }
    } catch (error) {
      hotkeyState = 'error';
      hotkeyError = formatIpcError(error, 'Could not start shortcut capture');
      return;
    }
    recordingHotkey = true;
    hotkeyState = 'armed';
    capturedKeys = [];
    window.addEventListener('keydown', handleHotkeyKeydown, { capture: true });
    window.addEventListener('keyup', handleHotkeyKeyup, { capture: true });
    window.addEventListener('mousedown', cancelRecordingHotkey, { capture: true });
    window.addEventListener('blur', handleCaptureBlur);
  }

  function removeHotkeyCaptureListeners() {
    window.removeEventListener('keydown', handleHotkeyKeydown, { capture: true });
    window.removeEventListener('keyup', handleHotkeyKeyup, { capture: true });
    window.removeEventListener('mousedown', cancelRecordingHotkey, { capture: true });
    window.removeEventListener('blur', handleCaptureBlur);
  }

  async function cancelRecordingHotkey(e?: MouseEvent | KeyboardEvent) {
    if (e && (e.target as HTMLElement).closest('.keybind-btn, .secondary-keybind-btn')) return;
    if (recordingHotkey) {
      removeHotkeyCaptureListeners();
      recordingHotkey = false;
      hotkeyState = 'saving';
      capturedKeys = [];
      capture.reset();
      try {
        await invoke('set_hotkey_capture', { active: false });
        hotkeyState = 'idle';
      } catch (error) {
        hotkeyState = 'error';
        hotkeyError = formatIpcError(error, 'Could not restore shortcuts');
      }
    }
  }

  function handleCaptureBlur() { cancelRecordingHotkey(); }

  function handleHotkeyKeydown(e: KeyboardEvent) {
    e.preventDefault();
    e.stopPropagation();
    if (captureTarget === 'dictation' && e.code === 'Escape' && capturedKeys.length === 0) {
      cancelRecordingHotkey();
      return;
    }
    capturedKeys = capture.press(e.code, e.repeat, { Control: e.ctrlKey, Alt: e.altKey, Shift: e.shiftKey, Meta: e.metaKey });
    hotkeyState = capturedKeys.length ? 'first' : 'armed';
  }

  function handleHotkeyKeyup(e: KeyboardEvent) {
    e.preventDefault();
    e.stopPropagation();
    const keys = capture.release(e.code);
    if (keys) void finishRecordingHotkey(keys);
  }

  async function finishRecordingHotkey(keys: string[]) {
    removeHotkeyCaptureListeners();
    recordingHotkey = false;
    hotkeyState = 'saving';
    let outcome: 'success' | 'error' = 'success';
    let captureRestored = false;
    try {
      await invoke('set_hotkey_capture', { active: false });
      captureRestored = true;
      if (captureTarget === 'dictation') {
        const available = await invoke<boolean>('check_hotkey', { keys });
        if (!available) throw new Error('That shortcut is already assigned. Choose another combination.');
        await saveGeneralNative('hotkey', 'save_hotkey_if_unchanged', { keys }, keys);
        hotkey = keys;
        await loadHotkey();
      } else {
        if (keys.length !== 1 || /^(Control|Alt|Shift|Meta)/.test(keys[0]) || keys[0] === 'Fn') {
          throw new Error('Choose a single key without modifiers.');
        }
        await saveGeneralSetting(captureTarget === 'cancel' ? 'linux_cancel_key' : 'linux_handsfree_key', keys[0]);
        controlKeys[captureTarget] = keys[0];
      }
    } catch (error) {
      outcome = 'error';
      hotkeyError = formatIpcError(error, 'Could not save this shortcut');
    } finally {
      if (!captureRestored) {
        try {
          await invoke('set_hotkey_capture', { active: false });
        } catch (error) {
          outcome = 'error';
          hotkeyError = formatIpcError(error, 'Could not restore shortcuts');
        }
      }
      hotkeyState = outcome;
      feedbackTimer = setTimeout(() => { hotkeyState = 'idle'; }, outcome === 'success' ? HOTKEY_SUCCESS_MS : HOTKEY_ERROR_MS);
    }
  }

  onDestroy(() => {
    destroyed = true;
    if (recordingHotkey) void invoke('set_hotkey_capture', { active: false }).catch(() => {});
    clearTimeout(feedbackTimer);
    removeHotkeyCaptureListeners();
    capture.reset();
    recordingHotkey = false;
  });

  onMount(() => {
    let unlisten: (() => void) | undefined;
    let unlistenPill: (() => void) | undefined;
    let active = true;
    const onVisible = () => { if (document.visibilityState === 'visible') void refreshPillPlacement(); };
    if (isAndroid) {
      document.addEventListener('visibilitychange', onVisible);
      listen('verenu:android-pill-position-changed', () => void refreshPillPlacement())
        .then(cleanup => { if (active) unlistenPill = cleanup; else cleanup(); })
        .catch(() => {});
    }
    listenForSyncCompletion(() => {
      const cleanupVersion = appStore.cleanupChangeVersion;
      void loadSettingsSnapshot().then(({ cleanup_enabled: cleanup, transcription_language: language }) => {
        if (!active) return;
        if (cleanupVersion === appStore.cleanupChangeVersion) appStore.cleanupEnabled = cleanup ?? true;
        if (!languageDropdownOpen && language && transcriptionLanguages.some(option => option.code === language)) {
          selectedLanguage = language;
        }
      }).catch(() => {});
    }).then(cleanup => { if (active) unlisten = cleanup; else cleanup(); }).catch(() => {});
    return () => {
      active = false;
      unlisten?.();
      unlistenPill?.();
      document.removeEventListener('visibilitychange', onVisible);
    };
  });

  loadSettings();
</script>
<h2 class="settings-h">General</h2>
<p class="settings-lede">How you start and stop dictating, and the basics.</p>
<DictationProblems />

{#if isAndroid}
  <h3 class="settings-subhead first">Dictation pill</h3>
  <div class="setting-row" data-setting-target="general-hotkey">
    <div><div class="label">Dictation control</div><div class="desc">Open a text field, then tap the Verenu pill above your keyboard.</div></div>
    <span class="badge key-badge">Keyboard pill</span>
  </div>
  <div class="setting-row" data-setting-target="general-pill-position">
    <div>
      <div class="label">Pill position</div>
      <div class="desc">While the keyboard is open. You can also hold the pill and drag it.</div>
    </div>
    <CompactSelect value={pillPosition} options={pillPositionOptions} label="Pill position" onchange={savePillPosition} />
  </div>
  <div class="setting-row" data-setting-target="general-pill-dock-position">
    <div>
      <div class="label">Pill position without a keyboard</div>
      <div class="desc">When you keep dictating after the keyboard closes.</div>
    </div>
    <CompactSelect value={pillDockPosition} options={pillDockOptions} label="Pill position without a keyboard" onchange={savePillDockPosition} />
  </div>
  <div class="setting-row" data-setting-target="general-cover-keyboard-mic">
    <div>
      <div class="label">Cover the keyboard's mic button <InfoTip text="If the keyboard has no mic button, the pill uses the position above. The pill cannot be moved while it covers the button. Hold it and drag it to the top to hide it for 15 minutes." label="About Cover the keyboard's mic button" /></div>
      <div class="desc">Puts the pill over your keyboard's own voice button.</div>
    </div>
    <Toggle checked={coverKeyboardMic} onchange={handleCoverKeyboardMic} label="Cover the keyboard's mic button" bind:error={coverKeyboardMicError} />
  </div>
  <div class="setting-row" data-setting-target="general-hide-pill-offline">
    <div>
      <div class="label">Hide pill when offline <InfoTip text="This applies when any selected speech or cleanup model, including a backup, runs online. With only on-device models the pill stays. Turn this off if you use a model on your own network." label="About Hide pill when offline" /></div>
      <div class="desc">Hides the pill when your models need the internet and there is none.</div>
    </div>
    <Toggle checked={hidePillOffline} onchange={handleHidePillOffline} label="Hide pill when offline" bind:error={hidePillOfflineError} />
  </div>
{:else}
  <h3 class="settings-subhead first">Shortcuts</h3>
  <div class="setting-row" data-setting-target="general-hotkey">
    <div>
      <div class="label">Hotkey</div>
      <div id="hotkey-help" class="desc" class:hotkey-error={captureTarget === 'dictation' && Boolean(hotkeyError)} role={captureTarget === 'dictation' && hotkeyError ? 'alert' : undefined}>
        {(captureTarget === 'dictation' && hotkeyError) || (recordingHotkey && captureTarget === 'dictation' ? `Hold the keys you want, then let go to save. ${hotkeyRules} Press Escape or click outside to cancel.` : 'Hold it while you talk. Let go and Verenu types what you said.')}
      </div>
      {#if isMac && hotkey[0] === 'F5'}
        <div class="desc">If F5 opens macOS Dictation, turn Dictation off in System Settings > Keyboard, hold Fn with F5, or pick another key.</div>
      {/if}
      {#if isLinux && !isAndroid}<DesktopShortcutStatus id="dictation" />{/if}
    </div>
    <button
      bind:this={keybindEl}
      class="badge key-badge keybind-btn"
      onclick={(e) => startRecordingHotkey(e)}
      disabled={hotkeyState === 'saving' || (recordingHotkey && captureTarget !== 'dictation')}
      aria-label={recordingHotkey && captureTarget === 'dictation' ? 'Recording shortcut' : 'Change dictation hotkey'}
      aria-describedby="hotkey-help"
      class:recording={recordingHotkey && captureTarget === 'dictation'}
      class:armed={captureTarget === 'dictation' && hotkeyState === 'armed'}
      class:first={captureTarget === 'dictation' && hotkeyState === 'first'}
      class:saving={captureTarget === 'dictation' && hotkeyState === 'saving'}
      class:success={captureTarget === 'dictation' && hotkeyState === 'success'}
      class:error={captureTarget === 'dictation' && hotkeyState === 'error'}
    >
      {#key buttonText}
        <span aria-live="polite" in:fade={{ duration: motionMs(MOTION_MS.fast) }}>{#if typeof dictationButton === 'string'}{dictationButton}{:else}<Keycaps keys={dictationButton} />{/if}</span>
      {/key}
    </button>
  </div>
  {#if isLinux && !isAndroid}
    {#each secondaryControls as control}
      {@const status = desktopShortcut(control.id)}
      {@const capturing = recordingHotkey && captureTarget === control.id}
      <div class="setting-row" data-setting-target={control.target}>
        <div>
          <div class="label">{control.label}</div>
          <div id={`${control.id}-help`} class="desc" class:hotkey-error={captureTarget === control.id && Boolean(hotkeyError)} role={captureTarget === control.id && hotkeyError ? 'alert' : undefined}>
            {captureTarget === control.id && hotkeyError ? hotkeyError : capturing
              ? 'Press and release one key to save, including Escape. Click outside to cancel.'
              : control.description}
          </div>
          <DesktopShortcutStatus id={control.id as 'cancel' | 'handsfree'} />
        </div>
        <button class="badge key-badge secondary-keybind-btn" class:recording={capturing}
          disabled={hotkeyState === 'saving' || (recordingHotkey && !capturing)}
          aria-label={`Change ${control.label} shortcut`} aria-describedby={`${control.id}-help`}
          onclick={(e) => startRecordingHotkey(e, control.id)}>
          {#if capturing && !capturedKeys.length}Press a key…{:else}<Keycaps keys={capturing ? hotkeyKeys(capturedKeys) : [formatKeyLabel(controlKeys[control.id])]} />{#if !capturing}{status?.active === null || (status?.conflict && control.id === 'handsfree') ? ' · Unavailable' : status?.conflict ? ' · Conflict' : ''}{/if}{/if}
        </button>
      </div>
    {/each}
  {/if}
  <div class="setting-row" data-setting-target="general-copy-last">
    <div>
      <div class="label">Copy last dictation</div>
      <div class="desc">Puts your last dictation back on the clipboard.</div>
      {#if isLinux}<DesktopShortcutStatus id="copy" />{/if}
    </div>
    {#if copyShortcut.length}<Keycaps keys={copyShortcut} />{:else}<span class="desc">Unavailable</span>{/if}
  </div>
  {#if isWindows || isLinux}
    <div class="setting-row" data-setting-target="audio-mic-mute-button">
      <div>
        <div class="label">Use microphone mute button for dictation <InfoTip text="Mute, then unmute the selected microphone within about 3 seconds. This works with the system mixer and with USB or headset mute buttons. Your hotkey keeps working." label="About Use microphone mute button for dictation" /></div>
        <div class="desc">Mute and unmute your mic to start or stop hands-free dictation.</div>
      </div>
      <Toggle checked={micMuteButtonDictation} onchange={handleMicMuteButtonDictation} label="Use microphone mute button for dictation" bind:error={micMuteButtonDictationError} />
    </div>
  {/if}
{/if}

<h3 class="settings-subhead">Your voice</h3>
<MicrophonePicker value={selectedMic} target="general-microphone" onselect={saveMic} />
<div class="setting-row" data-setting-target="general-language">
  <div class="lang-setting-text"><div class="label">Spoken language</div><div class="desc">The language you speak.{languageScopeNote}</div></div>
  <Dropdown bind:open={languageDropdownOpen} closeSelector=".language-dropdown">
  <div class="ui-dropdown language-dropdown">
    <button
      class="ui-dropdown-trigger ui-dropdown-trigger--compact language-btn"
      use:animateWidth={{ text: getTranscriptionLanguageLabel(selectedLanguage) }}
      onclick={() => (languageDropdownOpen = !languageDropdownOpen)}
      aria-haspopup="listbox"
      aria-expanded={languageDropdownOpen}
      aria-controls={LANGUAGE_MENU_ID}
      aria-label="Spoken language"
    >
      <span>{getTranscriptionLanguageLabel(selectedLanguage)}</span>
      <span class="language-code">{selectedLanguage}</span>
      <svg class:open={languageDropdownOpen} width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
        <path d="m6 9 6 6 6-6"/>
      </svg>
    </button>
    {#if languageDropdownOpen}
      <div
        id={LANGUAGE_MENU_ID}
        class="ui-dropdown-menu ui-dropdown-menu--padded language-menu scroll-styled scroll-thumb-elev"
        role="listbox"
        use:keepInView
        aria-label="Spoken language options"
        in:fly={{ y: -motionPx(MOTION_PX.nudge), duration: motionMs(MOTION_MS.panel), easing: expoOut }}
        out:fade={{ duration: motionMs(MOTION_MS.fast) }}
      >
        {#each visibleLanguages as language}
          <button
            type="button"
            role="option"
            aria-selected={selectedLanguage === language.code}
            class="ui-dropdown-option language-item"
            class:active={selectedLanguage === language.code}
            onclick={() => saveLanguage(language.code)}
          >
            <span>{language.label}</span>
            <span>{language.code}</span>
          </button>
        {/each}
      </div>
    {/if}
  </div>
  </Dropdown>
</div>

<h3 class="settings-subhead">App</h3>
<QuickAppearance />
{#if !isAndroid}
  <div class="setting-row" data-setting-target="general-startup">
    <div><div class="label">Open at startup</div><div class="desc">Starts Verenu when you log in to this computer.</div></div>
    <Toggle checked={autostart} onchange={handleAutostart} label="Open at startup" bind:error={autostartError} />
  </div>
{/if}
<div class="setting-row" data-setting-target="general-legacy">
  <div><div class="label">Legacy pages</div><div class="desc">Shows the old App Mappings, Dictionary, and Snippets pages. Contexts replaced them.</div></div>
  <Toggle checked={appStore.legacyFeaturesEnabled} onchange={handleLegacyFeatures} label="Legacy pages" bind:error={legacyFeaturesToggleError} />
</div>
{#if legacyFeaturesError}
  <p class="settings-error" role="alert">{legacyFeaturesError}</p>
{/if}

{#if confirmLegacyOn}
  <ConfirmDialog
    title="Turn on Legacy pages?"
    body="The App Mappings, Dictionary, and Snippets pages come back. They are no longer updated, so expect rough edges. You can turn them off again."
    confirmLabel="Turn on"
    oncancel={() => (confirmLegacyOn = false)}
    onconfirm={confirmLegacyOnAction}
  />
{/if}

<style>
  .keybind-btn, .secondary-keybind-btn {
    cursor: pointer;
    transition:
      width 240ms cubic-bezier(0.22, 1, 0.36, 1),
      background 0.18s cubic-bezier(0.22, 1, 0.36, 1),
      color 0.18s cubic-bezier(0.22, 1, 0.36, 1),
      transform 0.18s cubic-bezier(0.22, 1, 0.36, 1),
      box-shadow 0.18s cubic-bezier(0.22, 1, 0.36, 1),
      border-color 0.18s cubic-bezier(0.22, 1, 0.36, 1),
      opacity 0.18s cubic-bezier(0.22, 1, 0.36, 1);
    user-select: none;
    transform-origin: center;
    white-space: normal;
    max-width: 100%;
    overflow-wrap: anywhere;
  }
  .desc.hotkey-error { color: var(--danger); }
  .keybind-btn:hover, .secondary-keybind-btn:hover { background: var(--control-hover); }
  .keybind-btn.recording, .secondary-keybind-btn.recording { background: var(--accent); border-color: var(--accent); color: var(--on-accent); animation: pulse 1.5s infinite; }
  .keybind-btn.armed { transform: scale(1.02); }
  .keybind-btn.first { transform: scale(1.03); box-shadow: 0 0 0 1px color-mix(in srgb, var(--accent) 40%, transparent); }
  .keybind-btn.saving { opacity: 0.9; }
  .keybind-btn.success { background: color-mix(in srgb, var(--accent) 82%, white 18%); border-color: transparent; color: var(--on-accent); transform: scale(1.03); }
  .keybind-btn.error { background: var(--danger-bg); color: var(--danger); border-color: var(--danger-line); animation: none; }
  @keyframes pulse { 0%, 100% { opacity: 1; } 50% { opacity: 0.7; } }
  .lang-setting-text { min-width: 0; flex: 1; padding-right: 14px; }
  .language-btn { max-width: 210px; }
  .language-btn span:first-child { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 140px; }
  .language-code {
    font-family: var(--mono);
    font-size: var(--fs-caption);
    color: var(--ink-mute);
    text-transform: uppercase;
  }
  .language-menu {
    min-width: 220px;
    max-width: 280px;
    max-height: 260px;
  }
  .language-item {
    display: flex;
    gap: 12px;
    justify-content: space-between;
  }
  .language-item span:last-child {
    color: var(--ink-faint);
    font-family: var(--mono);
    font-size: var(--fs-caption);
    text-transform: uppercase;
  }
</style>
