<script lang="ts">
  import { formatIpcError } from '../../errors';
  import { onDestroy, onMount } from 'svelte';
  import { listenForSyncCompletion } from '../../syncStore.svelte';
  import { emit, invoke, listen } from '../../tauri';
  import { fade } from 'svelte/transition';
  import { isAndroid, isLinux, isMac, isWindows, formatKeyLabel, defaultHotkey } from '../../platform';
  import Toggle from '../Toggle.svelte';
  import CompactSelect from '../CompactSelect.svelte';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import Dropdown from '../Dropdown.svelte';
  import { phone } from '../../phone/phone.svelte';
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
    androidPillPlace,
    androidPillPosition,
    type AndroidPillPlace,
    type AndroidPillPosition,
    type AndroidPillScreenPosition,
    type AppearanceMode,
  } from '../../settings';
  import { MOTION_MS, motionMs, animateWidth, menuPop } from '../../motion';
  import {
    getTranscriptionLanguageLabel,
    transcriptionLanguages,
    type TranscriptionLanguageCode,
  } from '../../transcriptionLanguages';
  import { fitMenu } from '../../menuFit';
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
  let pillPosition = $state<AndroidPillPosition>(DEFAULT_ANDROID_PILL_POSITION);
  let pillDockPosition = $state<AndroidPillScreenPosition>(DEFAULT_ANDROID_PILL_DOCK_POSITION);
  let coverKeyboardMic = $state(true);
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

  const pillPlace = $derived(coverKeyboardMic ? 'mic' : androidPillPlace(pillPosition, DEFAULT_ANDROID_PILL_POSITION));
  const pillPlaceOptions: { value: AndroidPillPlace; label: string }[] = [
    { value: 'mic', label: "On the keyboard's mic button" },
    { value: 'free', label: 'Where I drop it' },
    ...ANDROID_PILL_POSITION_OPTIONS.map(({ id, label }) => ({ value: id, label })),
  ];
  const pillDockPlace = $derived(androidPillPlace(pillDockPosition, DEFAULT_ANDROID_PILL_DOCK_POSITION));
  const pillDockOptions: { value: AndroidPillPlace; label: string }[] = [
    { value: 'free', label: 'Where I drop it' },
    ...ANDROID_PILL_SCREEN_POSITION_OPTIONS.map(({ id, label }) => ({ value: id, label })),
  ];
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
    if (recordingHotkey && captureTarget === 'dictation') return capturedKeys.length ? hotkeyKeys(capturedKeys) : 'Press keys, Esc to cancel';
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

  function applyPillPlacement(position: AndroidPillPosition | null, dock: AndroidPillScreenPosition | null, cover: boolean | null) {
    pillPosition = position ?? DEFAULT_ANDROID_PILL_POSITION;
    pillDockPosition = dock ?? DEFAULT_ANDROID_PILL_DOCK_POSITION;
    coverKeyboardMic = cover ?? true;
  }

  async function refreshPillPlacement() {
    if (!isAndroid) return;
    try {
      const [position, dock, cover] = await Promise.all([
        invoke<AndroidPillPosition | null>('get_setting', { key: 'android_pill_position' }),
        invoke<AndroidPillScreenPosition | null>('get_setting', { key: 'android_pill_dock_position' }),
        invoke<boolean | null>('get_setting', { key: 'android_pill_cover_keyboard_mic' }),
      ]);
      if (!destroyed) applyPillPlacement(position, dock, cover);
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
    if (legacyVersion === appStore.legacyFeaturesChangeVersion) appStore.legacyFeaturesEnabled = settings?.legacy_features_enabled ?? false;
    applyPillPlacement(
      (settings?.android_pill_position ?? null) as AndroidPillPosition | null,
      (settings?.android_pill_dock_position ?? null) as AndroidPillScreenPosition | null,
      settings?.android_pill_cover_keyboard_mic ?? null,
    );

    hidePillOffline = settings?.android_pill_hide_offline ?? true;

    if (snapshotResult.status === 'rejected') console.error('GeneralSection: settings snapshot failed:', snapshotResult.reason);
  }

  /** On the mic button, the saved position stays as the place for keyboards without one. */
  async function savePillPlace(place: AndroidPillPlace) {
    const cover = place === 'mic';
    try {
      if (!cover) {
        pillPosition = androidPillPosition(place, pillPosition);
        await saveGeneralSetting('android_pill_position', pillPosition);
      }
      coverKeyboardMic = cover;
      await saveGeneralSetting('android_pill_cover_keyboard_mic', cover);
    } catch (err) {
      console.error('save pill position failed:', err);
      void refreshPillPlacement();
    }
  }

  async function savePillDockPlace(place: AndroidPillPlace) {
    pillDockPosition = androidPillPosition(place as AndroidPillScreenPosition | 'free', pillDockPosition);
    try {
      await saveGeneralSetting('android_pill_dock_position', pillDockPosition);
    } catch (err) {
      console.error('save pill dock position failed:', err);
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
<DictationProblems />

{#if isAndroid}
  <h3 class="settings-subhead first">Dictation pill</h3>
  <div class="setting-row" data-setting-target="general-hotkey">
    <div><div class="label">Dictation control</div></div>
    <span class="badge key-badge">Keyboard pill</span>
  </div>
  <div class="setting-row" data-setting-target="general-pill-position">
    <div>
      <div class="label">Pill position <InfoTip text="You can also drag the pill to any edge of the screen. Drag it to the bottom of the screen to hide it for 15 minutes. Hold it still to talk, and let go to finish." label="About Pill position" /></div>
    </div>
    <CompactSelect value={pillPlace} options={pillPlaceOptions} label="Pill position" onchange={savePillPlace} />
  </div>
  <div class="setting-row" data-setting-target="general-pill-dock-position">
    <div>
      <div class="label">Pill position without a keyboard</div>
    </div>
    <CompactSelect value={pillDockPlace} options={pillDockOptions} label="Pill position without a keyboard" onchange={savePillDockPlace} />
  </div>
  <div class="setting-row" data-setting-target="general-hide-pill-offline">
    <div>
      <div class="label">Hide pill when offline <InfoTip text="This applies when any selected speech or cleanup model, including a backup, runs online. With only on-device models the pill stays. Turn this off if you use a model on your own network." label="About Hide pill when offline" /></div>
    </div>
    <Toggle checked={hidePillOffline} onchange={handleHidePillOffline} label="Hide pill when offline" bind:error={hidePillOfflineError} />
  </div>
{:else}
  <h3 class="settings-subhead first">Shortcuts</h3>
  <div class="setting-row" data-setting-target="general-hotkey">
    <div>
      <div class="label">Hotkey</div>
      <div id="hotkey-help" class="desc" class:sr-only={captureTarget !== 'dictation' || !hotkeyError} class:hotkey-error={captureTarget === 'dictation' && Boolean(hotkeyError)} role={captureTarget === 'dictation' && hotkeyError ? 'alert' : undefined}>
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
          <div id={`${control.id}-help`} class="desc" class:sr-only={captureTarget !== control.id || !hotkeyError} class:hotkey-error={captureTarget === control.id && Boolean(hotkeyError)} role={captureTarget === control.id && hotkeyError ? 'alert' : undefined}>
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
      {#if isLinux}<DesktopShortcutStatus id="copy" />{/if}
    </div>
    {#if copyShortcut.length}<Keycaps keys={copyShortcut} />{:else}<span class="desc">Unavailable</span>{/if}
  </div>
{/if}

<h3 class="settings-subhead">Your voice</h3>
<MicrophonePicker value={selectedMic} target="general-microphone" onselect={saveMic} />
<div class="setting-row" data-setting-target="general-language">
  <div class="lang-setting-text"><div class="label">Spoken language</div>{#if languageScopeNote}<div class="desc">{languageScopeNote.trim()}</div>{/if}</div>
  {#if phone.on}
    <CompactSelect value={selectedLanguage} options={visibleLanguages.map((language) => ({ value: language.code, label: language.label }))} label="Spoken language" onchange={saveLanguage} />
  {:else}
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
        use:fitMenu
        aria-label="Spoken language options"
        transition:menuPop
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
  {/if}
</div>

<h3 class="settings-subhead">App</h3>
{#if isAndroid}<QuickAppearance />{/if}
{#if !isAndroid}
  <div class="setting-row" data-setting-target="general-startup">
    <div><div class="label">Open at startup</div></div>
    <Toggle checked={autostart} onchange={handleAutostart} label="Open at startup" bind:error={autostartError} />
  </div>
{/if}
<div class="setting-row" data-setting-target="general-legacy">
  <div><div class="label">Legacy pages</div></div>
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
  /* The key caps are the button. There is no box around them. */
  :is(.keybind-btn, .secondary-keybind-btn).key-badge {
    max-width: 100%;
    margin-right: -6px;
    padding: 4px 6px;
    border-color: transparent;
    border-radius: var(--r-sm);
    color: var(--ink-strong);
    cursor: pointer;
    font-family: var(--sans);
    font-size: 12.5px;
    letter-spacing: 0;
    overflow-wrap: anywhere;
    user-select: none;
    white-space: normal;
    transition:
      width 240ms var(--ui-ease-out),
      background-color var(--ui-duration-fast) var(--ui-ease-out),
      color var(--ui-duration-fast) var(--ui-ease-out),
      opacity var(--ui-duration-fast) var(--ui-ease-out);
  }
  .keybind-btn :global(kbd), .secondary-keybind-btn :global(kbd) {
    transition: transform var(--ui-duration-fast) var(--ui-ease-out), box-shadow var(--ui-duration-fast) var(--ui-ease-out), border-color var(--ui-duration-fast) var(--ui-ease-out), background-color var(--ui-duration-fast) var(--ui-ease-out), color var(--ui-duration-fast) var(--ui-ease-out);
  }
  /* A key comes up under the pointer and goes down when pressed. */
  :is(.keybind-btn, .secondary-keybind-btn):hover:not(:disabled) :global(kbd) { transform: translateY(-1px); box-shadow: 0 3px 0 var(--line-strong); }
  :is(.keybind-btn, .secondary-keybind-btn):active:not(:disabled) :global(kbd) { transform: translateY(2px); box-shadow: 0 0 0 var(--line-strong); }
  :is(.keybind-btn, .secondary-keybind-btn).recording { color: var(--accent-ink); font-weight: 500; }
  :is(.keybind-btn, .secondary-keybind-btn).recording :global(kbd) { transform: translateY(2px); box-shadow: 0 0 0 var(--line-strong); border-color: var(--accent); background: var(--accent); color: var(--on-accent); }
  .keybind-btn.saving { opacity: 0.7; }
  .keybind-btn.success { color: var(--success); font-weight: 500; }
  .keybind-btn.success :global(kbd) { border-color: var(--success); animation: key-up 260ms var(--ui-ease-spring); }
  .keybind-btn.error { color: var(--danger); font-weight: 500; }
  .desc.hotkey-error { color: var(--danger); }
  @keyframes key-up { from { transform: translateY(2px); } }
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
