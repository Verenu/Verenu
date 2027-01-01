<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { appStore } from './lib/stores';
  import { cleanupPromptEditor } from './lib/stores.svelte';
  import { isMac, isWindows, isLinuxDesktop } from './lib/platform';
  import Sidebar from './lib/components/layout/Sidebar.svelte';
  import Home from './lib/views/Home.svelte';
  import DeferredView from './lib/components/DeferredView.svelte';
  import { lazyComponent } from './lib/lazyComponent.svelte';
  import { navigation, pages } from './lib/navigation.svelte';
  import { isBrowserDevSession } from './lib/devSession';
  import AgentAccessibilityDump from './lib/components/AgentAccessibilityDump.svelte';
  import AgentApproval from './lib/components/AgentApproval.svelte';
  import Settings from './lib/views/Settings.svelte';
  import SubAppSheet from './lib/components/SubAppSheet.svelte';
  import Callout from './lib/components/Callout.svelte';
  import UpdateNotices from './lib/components/UpdateNotices.svelte';
  import LegalConsentScreen from './lib/legal/LegalConsentScreen.svelte';
  import { consentStore, handleConsentError, loadConsent, startConsentListener } from './lib/legal/consentStore.svelte';
  import ConsentFlowDialog from './lib/legal/ConsentFlowDialog.svelte';
  import DeletionPendingScreen from './lib/legal/DeletionPendingScreen.svelte';
  import { needsConsentPrompt } from './lib/legal/consent';
  import { contextsStore, loadContexts } from './lib/contextsStore.svelte';
  import { SUB_APP_CAPTURED_EVENT, SUB_APP_CAPTURE_FAILED_EVENT, type SubAppCapture } from './lib/subApps';
  import { hearWhatWaited, keepPage } from './lib/pageMemory.svelte';
  import { startSyncListeners, syncStore } from './lib/syncStore.svelte';
  import { getVersion, invoke, isTauriRuntime, listen } from './lib/tauri';
  import { startAutomaticUpdateChecks } from './lib/updates';
  import { startPolling } from './lib/polling';
  import { startGithubRefresh } from './lib/githubStore.svelte';
  import { startT3Refresh } from './lib/t3Store.svelte';
  import { localSttStore, startLocalSttListeners } from './lib/localSttStore.svelte';
  import { cleanupDownload, resumeCleanupDownload } from './lib/setup/cleanupDownload.svelte';
  import { resumeSpeechUpgrade } from './lib/setup/speechUpgrade.svelte';
  import { setupTest } from './lib/setup/tryRecorder.svelte';
  import { startLocalLlmListeners } from './lib/localLlmStore.svelte';
  import { startDownloadManagerListeners } from './lib/downloadManager.svelte';
  import { refreshTranscriptionModel } from './lib/transcriptionModelStore.svelte';
  import { startDictationFailureTracking } from './lib/dictationHealthStore.svelte';
  import { startProviderStatusChecks } from './lib/serviceStatus';
  import { crashFrames } from './lib/crashFrames';
  import { classifyIpcError, errorClass, fixLabelForKind, settingsSectionForKind, severityForKind, type ErrorKind } from './lib/errors';
  import { SETTINGS_SAVE_ERROR_EVENT } from './lib/settings';
  import type { SettingsSectionId } from './lib/settingsSections';
  import { scrollEdges } from './lib/scrollFade';
  import { NAV_ORDER, SETTINGS_SECTION_ORDER, directionFromOrder, noticeSlide, setSheetMotion } from './lib/motion';
  import { icons } from './lib/icons';
  import { applyAccentTheme, normalizeAccentColor } from './lib/accentTheme';
  import { OMARCHY_THEME_EVENT, applyOmarchyPalette, effectiveAccent, isOmarchyTheme, resolvePalette, type OmarchyTheme } from './lib/omarchyTheme';
  import { normalizeCustomTheme, normalizeSavedThemes } from './lib/customTheme';
  import { themeEditor } from './lib/themeEditor.svelte';
  import { broadcastAppearance } from './lib/appearanceActions';
  import { applyInterfaceFont, normalizeInterfaceFont } from './lib/interfaceFont';
  import ThemeEditorDock from './lib/components/settings/ThemeEditorDock.svelte';
  import { isAndroid } from './lib/platform';
  import PhoneShell from './lib/phone/PhoneShell.svelte';
  import { startBack } from './lib/phone/back';
  import { onShowSync, setNativeTheme } from './lib/phone/native';
  import { isObserverLoopNotice } from './lib/frontendLog';
  import { startPill } from './lib/phone/pill';
  import { phone } from './lib/phone/phone.svelte';
  import WindowControls from './lib/components/layout/WindowControls.svelte';
  import {
    snapshotForSize,
    trackViewport,
    type ViewportSnapshot,
  } from './lib/android/viewport';

  type EffectiveTheme = 'light' | 'dark';
  const setup = lazyComponent(() => import('./lib/views/Setup.svelte'));
  const devPanel = lazyComponent(() => import('./lib/components/DevSessionPanel.svelte'));
  const cleanupModal = lazyComponent(() => import('./lib/components/settings/CleanupPromptModal.svelte'));
  const syncModal = lazyComponent(() => import('./lib/components/settings/SyncPairModal.svelte'));
  const syncLinkModal = lazyComponent(() => import('./lib/components/settings/SyncLinkModal.svelte'));
  const pairedDialog = lazyComponent(() => import('./lib/components/settings/sync/PairedDialog.svelte'));
  const pageNavigation = navigation(
    () => appStore.currentPage,
    (page) => page === 'home' ? null : pages[page],
  );
  import type { AppearanceMode } from './lib/settings';
  type NativeTitleBarMetrics = {
    height: number;
    leftInset: number;
    rightInset: number;
    scaleFactor: number;
    canMinimize?: boolean;
    canMaximize?: boolean;
  };

  /** In full screen macOS takes the traffic lights away, and the space for them goes too. */
  let macFullscreen = $state(false);
  let titleBarMetrics = $state.raw<NativeTitleBarMetrics | null>(null);
  const showWindowControls = isLinuxDesktop && (isTauriRuntime() ||
    (import.meta.env.DEV && localStorage.getItem('verenu-dev-window-controls') === '1'));

  function applyNativeTitleBarMetrics(metrics: NativeTitleBarMetrics | null) {
    if (!metrics) return;
    titleBarMetrics = metrics;
    const root = document.documentElement;
    root.style.setProperty('--native-titlebar-height', `${metrics.height}px`);
    root.style.setProperty('--native-caption-left-inset', `${metrics.leftInset}px`);
    root.style.setProperty('--native-caption-right-inset', `${metrics.rightInset}px`);
  }

  function systemTheme(): EffectiveTheme {
    return window.matchMedia?.('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
  }

  function activePalette() {
    return resolvePalette(appStore.appearanceMode, appStore.omarchyTheme, appStore.customTheme);
  }

  function effectiveTheme(mode: AppearanceMode): EffectiveTheme {
    if (mode === 'system' || mode === 'omarchy' || mode === 'custom') return activePalette()?.mode ?? systemTheme();
    return mode;
  }

  function applyTheme() {
    const theme = effectiveTheme(appStore.appearanceMode);
    document.documentElement.dataset.theme = theme;
    applyOmarchyPalette(document.documentElement, activePalette());
    if (isAndroid) setNativeTheme(theme === 'dark');
    if ((isWindows || isLinuxDesktop) && isTauriRuntime()) {
      const rootStyles = getComputedStyle(document.documentElement);
      const surface = rootStyles.getPropertyValue('--paper').trim();
      const text = rootStyles.getPropertyValue('--ink').trim();
      const border = rootStyles.getPropertyValue('--line').trim();
      const hover = rootStyles.getPropertyValue('--control-hover').trim();
      const sidebarSurface = rootStyles.getPropertyValue('--sidebar-bg').trim();
      const appEl = document.querySelector('.app');
      const sidebarWidth = (appEl ? getComputedStyle(appEl) : rootStyles)
        .getPropertyValue('--sidebar-w')
        .trim();
      invoke('set_native_titlebar_theme', {
        dark: theme === 'dark',
        surface: surface || null,
        text: text || null,
        border: border || null,
        hover: hover || null,
        sidebarSurface: sidebarSurface || null,
        sidebarWidth: sidebarWidth || null,
      }).catch((error) => {
        console.error('Failed to sync native title bar theme:', error);
      });
    }
  }

  $effect(() => {
    appStore.appearanceMode;
    appStore.omarchyTheme;
    appStore.customTheme;
    if (typeof document !== 'undefined') applyTheme();
  });

  $effect(() => {
    const accentColor = effectiveAccent(appStore.accentColor, activePalette());
    if (typeof document !== 'undefined') applyAccentTheme(document.documentElement, accentColor);
  });

  $effect(() => {
    const font = appStore.interfaceFont;
    if (typeof document !== 'undefined') applyInterfaceFont(document.documentElement, font);
  });

  let viewport = $state<ViewportSnapshot>(
    snapshotForSize(1280, 800),
  );
  const compactNav = $derived(isAndroid && viewport.widthClass !== 'expanded');
  $effect(() => {
    appStore.mobileCompact = isAndroid && viewport.widthClass === 'compact';
  });

  let keyboardOpen = $state(false);
  // Popups are moved out of `.app`, so the root element says which layout is on.
  $effect.pre(() => {
    phone.on = compactNav;
    phone.wide = compactNav && viewport.widthClass === 'medium';
    phone.keyboard = compactNav && keyboardOpen;
    setSheetMotion(compactNav);
    if (!isAndroid) return;
    const root = document.documentElement.dataset;
    root.android = 'true';
    root.widthClass = viewport.widthClass;
    root.compactNav = String(compactNav);
    root.keyboard = keyboardOpen ? 'open' : 'closed';
    if (compactNav) root.phone = 'true';
    else delete root.phone;
  });
  let stableViewport = { width: 0, height: 0 };
  function nativeKeyboardOpen(): boolean | null {
    const value = (window as any).VerenuInsets?.imeVisible?.();
    return typeof value === 'boolean' ? value : null;
  }
  function trackKeyboard(snapshot: ViewportSnapshot) {
    if (!isAndroid) return;
    const native = nativeKeyboardOpen();
    if (native !== null) {
      keyboardOpen = native;
      return;
    }
    if (Math.abs(snapshot.widthDp - stableViewport.width) > 1) {
      stableViewport = { width: snapshot.widthDp, height: snapshot.heightDp };
    } else if (snapshot.heightDp > stableViewport.height) {
      stableViewport.height = snapshot.heightDp;
    }
    keyboardOpen = snapshot.heightDp < stableViewport.height - 140;
  }

  let errorToast = $state('');
  let errorToastKind = $state<ErrorKind | null>(null);
  let toastTimer: ReturnType<typeof setTimeout>;
  let modelNotice = $state('');
  let modelNoticeTimer: ReturnType<typeof setTimeout>;
  let offlineDismissed = $state(false);
  let contentEl = $state<HTMLDivElement | null>(null);
  const offlineIcon = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">${icons.wifiOff}</svg>`;
  let fadeTop = $state(false);
  let fadeBottom = $state(false);

  $effect(() => {
    if (appStore.isOnline) offlineDismissed = false;
  });

  /** The first Tab stop. The target is focusable only while it is needed, so clicks never move focus to it. */
  function skipToContent() {
    const target = appStore.settingsOpen ? document.querySelector<HTMLElement>('.settings-body') : contentEl;
    if (!target) return;
    target.tabIndex = -1;
    target.addEventListener('blur', () => target.removeAttribute('tabindex'), { once: true });
    target.focus({ preventScroll: true });
  }

  /** A page further down the rail comes up from below, and one further up comes down from above. */
  let pageFrom = $state(1);
  let shownPage: string = pageNavigation.current;
  $effect.pre(() => {
    const next = pageNavigation.current;
    if (next === shownPage) return;
    pageFrom = directionFromOrder(shownPage, next, NAV_ORDER);
    shownPage = next;
    arriving = true;
  });
  /** Only while a page arrives. A menu or dialog that opens on it later has its own entrance. */
  let arriving = $state(true);
  $effect(() => {
    if (!arriving) return;
    const timer = setTimeout(() => { arriving = false; }, 450);
    return () => clearTimeout(timer);
  });

  const PAGE_TEARDOWN_MS = 260;

  /** Holds the hidden page back so taking it apart never lands in the first frames of the next one. */
  function deferTeardown(_node: Element) {
    return { duration: PAGE_TEARDOWN_MS };
  }

  $effect(() => {
    const active = pageNavigation.current;
    if (!contentEl) return;
    for (const wrapper of contentEl.querySelectorAll<HTMLElement>('.page-wrapper')) {
      // Going back before teardown revives the same wrapper, so derive its state here.
      const leaving = wrapper.dataset.page !== active;
      wrapper.inert = leaving;
      wrapper.hidden = leaving;
      if (leaving) wrapper.setAttribute('aria-hidden', 'true');
      else wrapper.removeAttribute('aria-hidden');
    }
    contentEl.scrollTop = 0;
  });

  $effect(() => {
    if (
      !appStore.legacyFeaturesEnabled &&
      (appStore.currentPage === 'dictionary' || appStore.currentPage === 'snippets')
    ) {
      appStore.currentPage = 'contexts';
    } else if (appStore.legacyFeaturesEnabled && appStore.currentPage === 'contexts') {
      appStore.currentPage = 'home';
    }
  });

  const deletionPending = $derived(consentStore.loaded && consentStore.state?.status === 'deletion_pending');
  const consentPrompt = $derived(consentStore.loaded && needsConsentPrompt(consentStore.state));
  let prevSetupComplete = appStore.setupComplete;
  $effect(() => {
    const complete = appStore.setupComplete;
    if (prevSetupComplete === false && complete === true) {
      requestAnimationFrame(() => {
        document.querySelector<HTMLElement>('.sidebar .nav-item')?.focus();
      });
    }
    prevSetupComplete = complete;
  });

  $effect(() => {
    // Setup may end on a small speech model. Fetch the better one it chose.
    if (appStore.setupComplete && appStore.isOnline && !localSttStore.state.is_downloading) void resumeSpeechUpgrade();
  });
  let wasOffline = false;
  $effect(() => {
    // The same for the cleanup model.
    if (!appStore.isOnline) { wasOffline = true; return; }
    const reconnected = wasOffline;
    wasOffline = false;
    if (appStore.setupComplete) untrack(() => void resumeCleanupDownload(reconnected));
  });
  $effect(() => cleanupDownload.settle());

  let connectivityInFlight = false;
  async function pingConnectivity() {
    if (connectivityInFlight) return;
    connectivityInFlight = true;
    try {
      appStore.isOnline = await invoke<boolean>('check_connectivity');
    } catch {
      appStore.isOnline = false;
    } finally {
      connectivityInFlight = false;
    }
  }

  function openNotificationDestination(destination: string) {
    if (destination === 'models' || destination === 'sync') {
      appStore.settingsAnimDir = directionFromOrder(
        appStore.settingsSection,
        destination,
        SETTINGS_SECTION_ORDER,
      );
      appStore.settingsSection = destination;
      appStore.settingsMobileList = false;
      appStore.settingsOpen = true;
      return;
    }

    appStore.settingsOpen = false;
    appStore.currentPage = 'home';
  }

  function openSettingsSection(section: SettingsSectionId) {
    appStore.settingsAnimDir = directionFromOrder(
      appStore.settingsSection,
      section,
      SETTINGS_SECTION_ORDER,
    );
    appStore.settingsSection = section;
    appStore.settingsMobileList = false;
    appStore.settingsOpen = true;
    errorToast = '';
    errorToastKind = null;
    clearTimeout(toastTimer);
  }

  function showErrorToast(raw: string) {
    const classified = classifyIpcError(raw);
    errorToast = classified.message;
    errorToastKind = raw ? classified.kind : null;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { errorToast = ''; errorToastKind = null; }, Math.min(20000, Math.max(8000, errorToast.length * 65)));
  }


  keepPage();

  onMount(() => {
    const stopGithubRefresh = startGithubRefresh();
    const stopT3Refresh = startT3Refresh();
    const stopFailureTracking = startDictationFailureTracking();
    let mounted = true;
    let cleanupFn: (() => void) | undefined;
    let stopNotificationClickListener: (() => void) | undefined;
    let stopConnectivityRecheckListener: (() => void) | undefined;
    let stopRecoveryWriteListener: (() => void) | undefined;
    let stopSettingsImportedListener: (() => void) | undefined;
    let stopAutomaticUpdateChecks: (() => void) | undefined;
    let stopLocalSttListeners: (() => void) | undefined;
    let stopLocalLlmListeners: (() => void) | undefined;
    let stopDownloadManagerListeners: (() => void) | undefined;
    let stopProviderStatusChecks: (() => void) | undefined;
    let stopSyncListeners: (() => void) | undefined;
    let stopTitleBarMetricsListener: (() => void) | undefined;
    let stopFullscreenListener: (() => void) | undefined;
    let stopModelNoticeListener: (() => void) | undefined;
    let stopConsentListener: (() => void) | undefined;
    let stopAgentContextsListener: (() => void) | undefined;
    let stopAgentSettingsListener: (() => void) | undefined;
    function refreshAgentAppearance() {
      const version = ++appStore.appearanceChangeVersion;
      if (themeEditor.open) {
        themeEditor.externalChange = true;
        themeEditor.error = 'Appearance changed outside this editor. Discard this draft and reopen the editor to use the latest settings.';
        return;
      }
      void Promise.all([
        invoke<AppearanceMode | null>('get_setting', { key: 'appearance_mode' }),
        invoke<string | null>('get_setting', { key: 'accent_color' }),
        invoke<unknown>('get_setting', { key: 'custom_theme' }),
        invoke<unknown>('get_setting', { key: 'custom_themes' }),
      ]).then(([mode, accent, theme, themes]) => {
        if (!mounted || version !== appStore.appearanceChangeVersion || themeEditor.open) return;
        if (mode === 'light' || mode === 'dark' || mode === 'system' || mode === 'omarchy' || mode === 'custom') appStore.appearanceMode = mode;
        appStore.accentColor = normalizeAccentColor(accent);
        appStore.customTheme = normalizeCustomTheme(theme);
        appStore.savedThemes = normalizeSavedThemes(themes);
        broadcastAppearance(appStore.appearanceMode, appStore.customTheme, appStore.accentColor);
      }).catch(error => console.error('refresh appearance settings failed', error));
    }
    window.addEventListener('verenu:refresh-agent-appearance', refreshAgentAppearance);
    function refreshInterfaceFont() {
      const version = ++appStore.interfaceFontChangeVersion;
      void invoke<unknown>('get_setting', { key: 'interface_font' })
        .then(value => { if (mounted && version === appStore.interfaceFontChangeVersion) appStore.interfaceFont = normalizeInterfaceFont(value); })
        .catch(error => console.error('read interface font failed', error));
    }
    function refreshNightlyArt() {
      const version = ++appStore.nightlyArtChangeVersion;
      void invoke<boolean | null>('get_setting', { key: 'nightly_art_enabled' })
        .then(value => { if (mounted && version === appStore.nightlyArtChangeVersion) appStore.nightlyArtEnabled = value ?? true; })
        .catch(error => console.error('read nightly art setting failed', error));
    }
    void listen('verenu:agent-contexts-changed', () => { void loadContexts(true); })
      .then(unlisten => { if (!mounted) unlisten(); else stopAgentContextsListener = unlisten; });
    void listen<string[] | null>('verenu:agent-settings-changed', (event) => {
      if (!event.payload || event.payload.includes('cleanup_enabled')) appStore.cleanupChangeVersion++;
      if (!event.payload || event.payload.some(key => ['appearance_mode', 'accent_color', 'custom_theme', 'custom_themes'].includes(key))) refreshAgentAppearance();
      if (!event.payload || event.payload.includes('interface_font')) refreshInterfaceFont();
      if (!event.payload || event.payload.includes('nightly_art_enabled')) refreshNightlyArt();
      if (!event.payload || event.payload.includes('legacy_features_enabled')) {
        const version = ++appStore.legacyFeaturesChangeVersion;
        void invoke<boolean | null>('get_setting', { key: 'legacy_features_enabled' }).then(value => {
          if (mounted && version === appStore.legacyFeaturesChangeVersion) appStore.legacyFeaturesEnabled = value ?? false;
        }).catch(error => console.error('refresh legacy settings failed', error));
      }
      window.dispatchEvent(new Event('verenu:setting-saved'));
      window.dispatchEvent(new CustomEvent('verenu:agent-settings-changed', { detail: event.payload }));
      if (!event.payload || event.payload.some(key => ['transcription_default_model', 'transcription_model', 'transcription_provider'].includes(key))) {
        void refreshTranscriptionModel();
      }
      if (!event.payload || event.payload.includes('cleanup_enabled')) {
        const version = appStore.cleanupChangeVersion;
        void invoke<boolean | null>('get_setting', { key: 'cleanup_enabled' }).then(value => {
          if (mounted && version === appStore.cleanupChangeVersion && typeof value === 'boolean') appStore.cleanupEnabled = value;
        }).catch(error => console.error('refresh cleanup setting failed', error));
      }
    }).then(unlisten => { if (!mounted) unlisten(); else stopAgentSettingsListener = unlisten; });
    void listen<string>('verenu:model-notice', (event) => {
      modelNotice = [modelNotice, event.payload].filter(Boolean).join(' ');
      clearTimeout(modelNoticeTimer);
      modelNoticeTimer = setTimeout(() => { modelNotice = ''; }, 12000);
    }).then(unlisten => { if (!mounted) unlisten(); else stopModelNoticeListener = unlisten; });
    const onSettingsSaveError = (event: Event) => {
      const message = (event as CustomEvent<unknown>).detail;
      showErrorToast(typeof message === 'string' ? message : '');
    };
    const reportFrontendException = (cause: unknown, event?: ErrorEvent) => {
      if (isTauriRuntime()) {
        void invoke('analytics_frontend_exception', {
          kind: 'frontend_unhandled',
          handled: false,
          class: errorClass(cause),
          frames: crashFrames(cause, event),
        }).catch(() => {});
      }
    };
    const onWindowError = (event: ErrorEvent) => { if (!isObserverLoopNotice(event.message)) reportFrontendException(event.error, event); };
    const onUnhandledRejection = (event: PromiseRejectionEvent) => reportFrontendException(event.reason);
    window.addEventListener(SETTINGS_SAVE_ERROR_EVENT, onSettingsSaveError);
    window.addEventListener('error', onWindowError);
    window.addEventListener('unhandledrejection', onUnhandledRejection);

    if ((isWindows || isLinuxDesktop) && isTauriRuntime()) {
      // A reopened window may get its title bar while the page starts, so listen before asking.
      listen<NativeTitleBarMetrics>('verenu:native-titlebar-metrics', (event) => applyNativeTitleBarMetrics(event.payload))
        .then((unlisten) => { stopTitleBarMetricsListener = unlisten; })
        .catch((error) => console.error('Failed to listen for native title bar metrics:', error))
        .then(() => invoke<NativeTitleBarMetrics>('get_native_titlebar_metrics'))
        .then(applyNativeTitleBarMetrics)
        .catch((error) => console.error('Failed to read native title bar metrics:', error));
    }

    if (isMac && isTauriRuntime()) {
      const mainWindow = getCurrentWindow();
      const readFullscreen = () => mainWindow.isFullscreen()
        .then((fullscreen) => { macFullscreen = fullscreen; })
        .catch((error) => console.error('Failed to read full screen state:', error));
      void readFullscreen();
      // Tauri also sends this when a full screen change has finished.
      mainWindow.onResized(readFullscreen)
        .then((unlisten) => { if (mounted) stopFullscreenListener = unlisten; else unlisten(); })
        .catch((error) => console.error('Failed to listen for full screen changes:', error));
    }

    async function readSettingsWithRetry<T>(read: () => Promise<T>, attempts = 5): Promise<T> {
      for (let attempt = 1; ; attempt++) {
        try {
          return await read();
        } catch (error) {
          if (attempt >= attempts || !mounted) throw error;
          await new Promise((resolve) => setTimeout(resolve, 300 * attempt));
        }
      }
    }

    async function reloadGlobalSettings() {
      try {
        const cleanupVersion = appStore.cleanupChangeVersion;
        const appearanceVersion = appStore.appearanceChangeVersion;
        const legacyVersion = appStore.legacyFeaturesChangeVersion;
        const savedThemesRead = readSettingsWithRetry(() =>
          invoke<unknown>('get_setting', { key: 'custom_themes' }),
        ).catch(() => null);
        const [done, appearance, accentColor, customTheme, forceSetupOnLaunch, cleanupEnabled, betaUpdatesEnabled, legacyFeaturesEnabled, ruinAccessibility, devModeOnStartup, subAppCaptureHotkey] = await readSettingsWithRetry(() => Promise.all([
          invoke<boolean | null>('get_setting', { key: 'setup_complete' }),
          invoke<AppearanceMode | null>('get_setting', { key: 'appearance_mode' }),
          invoke<string | null>('get_setting', { key: 'accent_color' }),
          invoke<unknown>('get_setting', { key: 'custom_theme' }),
          invoke<boolean | null>('get_setting', { key: 'force_setup_on_launch' }),
          invoke<boolean | null>('get_setting', { key: 'cleanup_enabled' }),
          invoke<boolean | null>('get_setting', { key: 'beta_updates_enabled' }),
          invoke<boolean | null>('get_setting', { key: 'legacy_features_enabled' }),
          invoke<boolean | null>('get_setting', { key: 'ruin_accessibility' }),
          invoke<boolean | null>('get_setting', { key: 'dev_mode_on_startup' }),
          invoke<string | null>('get_setting', { key: 'sub_app_capture_hotkey' }),
        ]));
        appStore.setupComplete = forceSetupOnLaunch ? false : done === true;
        refreshInterfaceFont();
        refreshNightlyArt();
        const savedThemes = await savedThemesRead;
        if (appearanceVersion === appStore.appearanceChangeVersion && !themeEditor.open) {
          appStore.savedThemes = normalizeSavedThemes(savedThemes);
          if (appearance === 'light' || appearance === 'dark' || appearance === 'system' || appearance === 'omarchy' || appearance === 'custom') {
            appStore.appearanceMode = appearance;
          }
          appStore.accentColor = normalizeAccentColor(accentColor);
          appStore.customTheme = normalizeCustomTheme(customTheme);
        }
        if (cleanupVersion === appStore.cleanupChangeVersion) appStore.cleanupEnabled = cleanupEnabled ?? true;
        appStore.betaUpdatesEnabled = betaUpdatesEnabled ?? false;
        if (legacyVersion === appStore.legacyFeaturesChangeVersion) appStore.legacyFeaturesEnabled = legacyFeaturesEnabled ?? false;
        appStore.ruinAccessibility = ruinAccessibility ?? false;
        appStore.devModeOnStartup = devModeOnStartup ?? false;
        appStore.subAppCaptureHotkey = typeof subAppCaptureHotkey === 'string' ? subAppCaptureHotkey : null;
        if (appStore.ruinAccessibility || appStore.devModeOnStartup) appStore.devModeEnabled = true;
      } catch {
        appStore.setupComplete = false;
      }
    }

    (async () => {
      await Promise.all([reloadGlobalSettings(), loadConsent()]);
      if (!mounted) return;
      try { stopSyncListeners = startSyncListeners(); }
      catch (error) { console.error('Failed to start sync listeners:', error); }

      const unlisten = await listen<string>('verenu:error', (ev) => {
        // Setup shows what went wrong with its test right where it happened.
        if (!setupTest.active) showErrorToast(ev.payload ?? '');
      });
      cleanupFn = unlisten;
      await hearWhatWaited();
    })();

    listen('verenu:settings-imported', () => {
      void reloadGlobalSettings();
    })
      .then((unlisten) => {
        if (!mounted) {
          unlisten();
          return;
        }
        stopSettingsImportedListener = unlisten;
      })
      .catch((error) => { console.warn('Failed to listen for settings-imported events:', error); });

    listen<string>('verenu:notification-clicked', (event) => {
      openNotificationDestination(event.payload);
    })
      .then((unlisten) => {
        if (!mounted) {
          unlisten();
          return;
        }
        stopNotificationClickListener = unlisten;
      })
      .catch((error) => { console.warn('Failed to listen for notification clicks:', error); });

    startConsentListener()
      .then((unlisten) => { if (!mounted) unlisten(); else stopConsentListener = unlisten; })
      .catch((error) => { console.warn('Failed to listen for new terms:', error); });

    listen('verenu:recheck-connectivity', () => void pingConnectivity())
      .then((unlisten) => {
        if (!mounted) {
          unlisten();
          return;
        }
        stopConnectivityRecheckListener = unlisten;
      })
      .catch((error) => { console.warn('Failed to listen for connectivity rechecks:', error); });

    listen('verenu:storage-full', () => {
      appStore.recoveryStorageWarning = true;
    })
      .then((unlisten) => {
        if (!mounted) {
          unlisten();
          return;
        }
        stopRecoveryWriteListener = unlisten;
      })
      .catch((error) => { console.warn('Failed to listen for storage-full events:', error); });

    try {
      if (!isBrowserDevSession()) stopAutomaticUpdateChecks = startAutomaticUpdateChecks();
    } catch (error) {
      console.error('Failed to start automatic update checks:', error);
    }

    try {
      stopLocalSttListeners = startLocalSttListeners();
      stopLocalLlmListeners = startLocalLlmListeners();
      stopDownloadManagerListeners = startDownloadManagerListeners();
      stopProviderStatusChecks = startProviderStatusChecks();
    } catch (error) {
      console.error('Failed to start listeners and status checks:', error);
    }

    refreshTranscriptionModel().catch((error) => {
      console.error('Failed to load transcription model:', error);
    });

    getVersion()
      .then((version) => { appStore.appVersion = version; })
      .catch((error) => { console.error('Failed to read app version:', error); });

    const openSubAppCapture = async (capture: SubAppCapture | null) => {
      if (!capture) return;
      await loadContexts();
      contextsStore.subAppSheet = { mode: 'capture', capture };
    };
    const stopSubAppListeners: Array<() => void> = [];
    if (isTauriRuntime()) {
      void listen<SubAppCapture>(SUB_APP_CAPTURED_EVENT, () => {
        void invoke<SubAppCapture | null>('take_pending_sub_app_capture').then(openSubAppCapture);
      }).then((unlisten) => stopSubAppListeners.push(unlisten));
      void listen<string>(SUB_APP_CAPTURE_FAILED_EVENT, (event) => {
        showErrorToast(event.payload || 'Nothing to capture.');
      }).then((unlisten) => stopSubAppListeners.push(unlisten));
      void invoke<SubAppCapture | null>('take_pending_sub_app_capture')
        .then(openSubAppCapture)
        .catch(() => {});
    }

    let stopOmarchyTheme: (() => void) | undefined;
    if (isLinuxDesktop && isTauriRuntime()) {
      const setOmarchyTheme = (value: unknown) => {
        appStore.omarchyTheme = isOmarchyTheme(value) ? value : null;
      };
      invoke<OmarchyTheme | null>('get_omarchy_theme').then(setOmarchyTheme).catch(() => {});
      void listen<OmarchyTheme | null>(OMARCHY_THEME_EVENT, (event) => setOmarchyTheme(event.payload))
        .then((unlisten) => { stopOmarchyTheme = unlisten; });
    }

    const media = window.matchMedia?.('(prefers-color-scheme: dark)');
    const onSystemThemeChange = () => {
      if (appStore.appearanceMode === 'system') applyTheme();
    };
    media?.addEventListener?.('change', onSystemThemeChange);

    const connectivityPoll = startPolling(pingConnectivity, 60_000);

    const stopViewport = trackViewport(
      () => ({ width: window.innerWidth, height: window.innerHeight }),
      (snapshot) => { viewport = snapshot; trackKeyboard(snapshot); },
    );

    let stopInsets = () => {};
    let stopBack = () => {};
    let stopShowSync = () => {};
    let stopPill = () => {};
    if (isAndroid) {
      stopBack = startBack();
      stopShowSync = onShowSync(() => openNotificationDestination('sync'));
      stopPill = startPill();
      const applyInsets = () => {
        const px = Number((window as any).VerenuInsets?.bottomInsetCssPx?.());
        document.documentElement.style.setProperty(
          '--android-safe-bottom',
          `${Number.isFinite(px) ? Math.max(0, px) : 0}px`,
        );
      };
      applyInsets();
      const timers = [150, 600, 1500].map((ms) => window.setTimeout(applyInsets, ms));
      window.addEventListener('resize', applyInsets);
      let focusTimer: ReturnType<typeof setTimeout> | undefined;
      const revealFocused = (event: FocusEvent) => {
        const target = event.target;
        if (!(target instanceof HTMLElement) || !target.matches('input, textarea, [contenteditable="true"]')) return;
        clearTimeout(focusTimer);
        focusTimer = setTimeout(() => {
          if (target.isConnected) target.scrollIntoView({ block: 'center', behavior: 'smooth' });
        }, 320);
      };
      document.addEventListener('focusin', revealFocused);
      const onNativeIme = () => {
        const native = nativeKeyboardOpen();
        if (native !== null) keyboardOpen = native;
      };
      window.addEventListener('verenu-ime', onNativeIme);
      onNativeIme();
      stopInsets = () => {
        window.removeEventListener('verenu-ime', onNativeIme);
        timers.forEach((t) => window.clearTimeout(t));
        window.removeEventListener('resize', applyInsets);
        document.removeEventListener('focusin', revealFocused);
        clearTimeout(focusTimer);
      };
    }

    return () => {
      stopGithubRefresh();
      stopT3Refresh();
      stopFailureTracking();
      mounted = false;
      window.removeEventListener('verenu:refresh-agent-appearance', refreshAgentAppearance);
      stopInsets();
      stopBack();
      stopShowSync();
      stopPill();
      if (cleanupFn) cleanupFn();
      if (stopNotificationClickListener) stopNotificationClickListener();
      if (stopConnectivityRecheckListener) stopConnectivityRecheckListener();
      if (stopRecoveryWriteListener) stopRecoveryWriteListener();
      if (stopSettingsImportedListener) stopSettingsImportedListener();
      if (stopAutomaticUpdateChecks) stopAutomaticUpdateChecks();
      if (stopLocalSttListeners) stopLocalSttListeners();
      if (stopLocalLlmListeners) stopLocalLlmListeners();
      if (stopDownloadManagerListeners) stopDownloadManagerListeners();
      if (stopProviderStatusChecks) stopProviderStatusChecks();
      if (stopSyncListeners) stopSyncListeners();
      if (stopTitleBarMetricsListener) stopTitleBarMetricsListener();
      stopFullscreenListener?.();
      stopModelNoticeListener?.();
      stopConsentListener?.();
      stopAgentContextsListener?.();
      stopAgentSettingsListener?.();
      clearTimeout(modelNoticeTimer);
      window.removeEventListener(SETTINGS_SAVE_ERROR_EVENT, onSettingsSaveError);
      window.removeEventListener('error', onWindowError);
      window.removeEventListener('unhandledrejection', onUnhandledRejection);
      media?.removeEventListener?.('change', onSystemThemeChange);
      stopOmarchyTheme?.();
      for (const stop of stopSubAppListeners) stop();
      connectivityPoll.stop();
      stopViewport();
    };
  });
</script>


{#if isBrowserDevSession()}<DeferredView view={devPanel} />{/if}
<ConsentFlowDialog />
{#if !isAndroid}<AgentApproval />{/if}

<div
  class="app"
  class:app-windows={isWindows}
  class:app-linux={isLinuxDesktop}
  class:app-macos={isMac && !macFullscreen}
  data-android={isAndroid ? 'true' : 'false'}
  data-width-class={viewport.widthClass}
  data-compact-nav={compactNav ? 'true' : 'false'}
  data-keyboard={keyboardOpen ? 'open' : 'closed'}
>
  {#if !compactNav && appStore.setupComplete !== false && !consentPrompt && !deletionPending}
    <button type="button" class="skip-link" onclick={skipToContent}>Skip to content</button>
  {/if}
  {#if isLinuxDesktop || (isMac && !macFullscreen)}
    <div class="native-drag-region" data-tauri-drag-region aria-hidden="true"></div>
  {/if}
  {#if deletionPending}
    <DeletionPendingScreen />
  {:else if consentPrompt && appStore.setupComplete}
    <LegalConsentScreen mode={consentStore.state?.status === 'update_required' ? 'update' : 'first'} />
  {:else if appStore.setupComplete === false && consentStore.loaded}
    <div inert={appStore.settingsOpen} style:visibility={appStore.settingsOpen ? 'hidden' : 'visible'}>
      <DeferredView view={setup} />
    </div>
  {/if}
  <!-- Home stays hidden until the setup chunk arrives, so a new user never sees it flash past. -->
  {#if compactNav}
    <PhoneShell blocked={appStore.setupComplete === false || consentPrompt || deletionPending} />
  {:else}
  <div
    class="body"
    inert={appStore.setupComplete === false || consentPrompt || deletionPending}
    style:visibility={(appStore.setupComplete === false || (consentPrompt && appStore.setupComplete === null)) && !setup.component && !appStore.settingsOpen ? 'hidden' : null}
  >
    <div class="rail">
      <Sidebar />
    </div>
    <div class="content-fade content-fade-top" class:visible={fadeTop && !appStore.settingsOpen} aria-hidden="true"></div>
    <div class="content-fade content-fade-bottom" class:visible={fadeBottom && !appStore.settingsOpen} aria-hidden="true"></div>
    <div
      class="content scroll-styled"
      class:content-behind={appStore.settingsOpen}
      inert={appStore.settingsOpen || pageNavigation.pending}
      aria-busy={pageNavigation.pending}
      bind:this={contentEl}
      use:scrollEdges={(top, bottom) => { fadeTop = top; fadeBottom = bottom; }}
    >
      {#key pageNavigation.current}
        <div
          class="page-wrapper"
          class:arriving
          data-page={pageNavigation.current}
          style:--from="{pageFrom * 10}px"
          out:deferTeardown
        >
          {#if pageNavigation.current === 'home'}
            <Home />
          {:else}
            <DeferredView view={pages[pageNavigation.current]} />
          {/if}
        </div>
      {/key}
    </div>
    {#if pageNavigation.loading && !appStore.settingsOpen}
      <p class="navigation-loading" role="status">Loading page…</p>
    {/if}
  </div>
  <Settings />
  {/if}
  <ThemeEditorDock />
  {#if cleanupPromptEditor.open}
    <DeferredView view={cleanupModal} />
  {/if}
  {#if !syncStore.adding && syncStore.status?.pairing?.kind === 'incoming' && syncStore.status.pairing.phase !== 'failed'}
    <DeferredView view={syncModal} />
  {:else if syncStore.status?.introductions?.some((device) => device.state === 'asks')}
    <DeferredView view={syncLinkModal} />
  {/if}
  {#if syncStore.paired && !syncStore.adding}
    <DeferredView view={pairedDialog} />
  {/if}
  {#if contextsStore.subAppSheet}
    {#key contextsStore.subAppSheet}
      <SubAppSheet sheet={contextsStore.subAppSheet} onClose={() => (contextsStore.subAppSheet = null)} />
    {/key}
  {/if}

  {#if showWindowControls}
    <div class="window-controls-layer">
      <WindowControls minimize={titleBarMetrics?.canMinimize} maximize={titleBarMetrics?.canMaximize} />
    </div>
  {/if}

  <div class="notices" class:notices-full={appStore.setupComplete === false || consentPrompt || deletionPending}>
    {#if !isAndroid}<UpdateNotices />{/if}
    {#if modelNotice}
      <div class="notice model-notice" transition:noticeSlide>
        <Callout severity="info" onDismiss={() => { modelNotice = ''; clearTimeout(modelNoticeTimer); }} dismissLabel="Dismiss model notice">{modelNotice}</Callout>
      </div>
    {/if}
    {#if errorToast}
      <div class="notice error-toast" transition:noticeSlide>
        <Callout
          severity={errorToastKind ? severityForKind(errorToastKind) : 'error'}
          role="alert"
          action={errorToastKind && settingsSectionForKind(errorToastKind)
            ? { label: fixLabelForKind(errorToastKind) ?? 'Fix in Settings', onclick: () => errorToastKind === 'consent-required' ? handleConsentError('consent_required') : openSettingsSection(settingsSectionForKind(errorToastKind!)!) }
            : undefined}
          onDismiss={() => { errorToast = ''; errorToastKind = null; clearTimeout(toastTimer); }}
        >{errorToast}</Callout>
      </div>
    {/if}
    {#if !appStore.isOnline && !offlineDismissed && !appStore.settingsOpen && appStore.setupComplete !== false}
      <div class="notice offline-toast" transition:noticeSlide>
        <Callout severity="info" iconHtml={offlineIcon} dismissLabel="Dismiss offline notice" onDismiss={() => { offlineDismissed = true; }}>No internet connection</Callout>
      </div>
    {/if}
  </div>
</div>

<style>
  :global(*) {
    box-sizing: border-box;
  }

  :global(html, body) {
    margin: 0;
    padding: 0;
    overflow: hidden;
  }

  :global(body) {
    font-family: var(--sans);
    color: var(--ink-soft);
    background: var(--paper);
    font-size: 13.5px;
    line-height: 1.5;
    font-optical-sizing: auto;
    font-feature-settings: 'ss03', 'cv11';
    -webkit-font-smoothing: antialiased;
  }

  :global(button) {
    font-family: inherit;
    cursor: pointer;
  }

  .app {
    width: 100%;
    height: 100vh;
    height: 100dvh;
    background: var(--paper);
    display: flex;
    flex-direction: column;
    font-family: var(--sans);
    position: relative;
    padding-top: var(--safe-top);
    padding-left: var(--safe-left);
    padding-right: var(--safe-right);
  }

  .app.app-windows {
    /* The height is 0 below the standard Windows title bar. */
    --page-pad-y: max(20px, calc(var(--native-titlebar-height, 32px) + 10px));
  }

  .app.app-linux {
    --page-pad-y: clamp(20px, 2vw, 24px);
    --native-chrome-inline-clearance: max(0px, calc(var(--native-caption-right-inset, 44px) - var(--page-pad-x) + 8px));
    --native-chrome-below-clearance: max(0px, calc(var(--native-titlebar-height, 36px) - var(--page-pad-y) + 8px));
  }

  /* The traffic lights lie over the top of the sidebar, and what starts there moves down by this much. */
  .app.app-macos {
    --native-titlebar-height: 28px;
    --native-caption-right-inset: 0px;
    --traffic-lights: 22px;
  }
  .app.app-macos .skip-link { left: 84px; }
  /* Over Settings too. The sidebar comes later on the same layer, and its own top drags the window. */
  .app.app-macos .native-drag-region { z-index: 61; left: 0; }

  :global(.app.app-linux .native-chrome-corner--inline) {
    margin-right: var(--native-chrome-inline-clearance);
  }

  :global(.app.app-linux .native-chrome-corner--below) {
    margin-top: var(--native-chrome-below-clearance);
  }

  .native-drag-region {
    position: absolute;
    z-index: 59;
    top: 0;
    left: var(--sidebar-w);
    right: var(--native-caption-right-inset, 44px);
    /* No taller than the page's top margin, so it never covers a control in the page head. */
    height: min(var(--native-titlebar-height, 36px), var(--page-pad-y));
  }

  /* Above Settings, setup and consent, so the window can always be closed. */
  .window-controls-layer {
    position: absolute;
    top: 0;
    right: 0;
    z-index: 130;
  }

  .body {
    flex: 1;
    display: flex;
    min-height: 0;
    padding: 0 0 var(--app-gutter) 0;
    gap: var(--app-gutter);
    position: relative;
  }

  .rail {
    display: contents;
  }

  .app[data-compact-nav='true'] {
    --sidebar-w: 0px;
    --mobile-nav-h: calc(128px + max(12px, var(--safe-bottom)));
  }

  .app[data-android='true'] {
    --safe-top: 0px;
    --safe-bottom: var(--android-safe-bottom, 0px);
    --safe-left: 0px;
    --safe-right: 0px;
  }

  .app[data-compact-nav='true'] {
    --page-pad-x: 16px;
    --page-pad-y: 16px;
  }

  .content-fade {
    position: absolute;
    left: calc(var(--sidebar-w) + var(--app-gutter));
    right: var(--scrollbar-w, 0);
    height: 30px;
    pointer-events: none;
    z-index: 5;
    opacity: 0;
    transition: opacity 180ms ease;
  }

  .content-fade.visible { opacity: 1; }

  .content-fade-top {
    top: 0;
    background: linear-gradient(to bottom, var(--paper), transparent);
  }

  .content-fade-bottom {
    bottom: var(--app-gutter);
    background: linear-gradient(to top, var(--paper), transparent);
  }

  @media (prefers-reduced-motion: reduce) {
    .content-fade { transition: none; }
  }

  .content {
    flex: 1;
    background: transparent;
    overflow-y: auto;
    overflow-x: hidden;
    /* Keeps what the keyboard reaches out from under the fades. */
    scroll-padding-block: 34px;
    scrollbar-gutter: stable;
    position: relative;
    display: grid;
    justify-items: center;
    min-width: 0;
  }

  .content::-webkit-scrollbar-thumb { border: 3px solid var(--paper); }

  .navigation-loading {
    position: absolute;
    right: 24px;
    top: max(16px, calc(var(--native-titlebar-height, 0px) + 8px));
    z-index: 6;
    margin: 0;
    padding: 8px 12px;
    border: 1px solid var(--line);
    border-radius: var(--r-sm);
    background: var(--paper);
    color: var(--ink-mute);
    font-size: 12px;
  }

  /* Settings covers the page. Going either way, the page that is left is gone at once and the new one settles in, so two never show together. */
  .content { animation: page-back var(--ui-duration-base) var(--ui-ease-out); }

  .content.content-behind {
    opacity: 0;
    transform: translate3d(0, 10px, 0);
    visibility: hidden;
    animation: none;
  }

  .page-wrapper {
    grid-area: 1 / 1;
    width: 100%;
    max-width: 100%;
    min-width: 0;
    min-height: calc(100% + 1px);
    padding-right: 14px;
    animation: page-settle var(--ui-duration-base) var(--ui-ease-out);
  }
  /* The parts of a page follow each other in, so the eye lands on the title and is led down. */
  .page-wrapper.arriving > :global(* > :nth-child(-n + 6)) { animation: part-settle 300ms var(--ui-ease-out) backwards; }
  .page-wrapper.arriving > :global(* > :nth-child(2)) { animation-delay: 30ms; }
  .page-wrapper.arriving > :global(* > :nth-child(3)) { animation-delay: 55ms; }
  .page-wrapper.arriving > :global(* > :nth-child(4)) { animation-delay: 75ms; }
  .page-wrapper.arriving > :global(* > :nth-child(n + 5):nth-child(-n + 6)) { animation-delay: 90ms; }

  .skip-link {
    position: absolute;
    z-index: 135;
    top: 10px;
    left: 10px;
    height: 32px;
    padding: 0 14px;
    border: 1px solid var(--line-strong);
    border-radius: var(--r-sm);
    background: var(--paper);
    color: var(--ink);
    font: 500 13px/30px var(--sans);
  }
  .skip-link:not(:focus) { opacity: 0; pointer-events: none; }
  .content:focus { outline: 0; }

  /* The leaving page is gone from the first frame. */
  /* !important: the phone layout sets a display of its own, and two pages must never show at once. */
  .page-wrapper:global(:is([hidden], [inert])) { display: none !important; }

  /* The first frame already shows the new page. Starting from nothing would flash an empty window. */
  @keyframes page-settle {
    from { opacity: 0.5; }
  }
  @keyframes page-back {
    from { opacity: 0.5; transform: translate3d(0, 10px, 0); }
  }
  @keyframes part-settle {
    from { opacity: 0.5; transform: translate3d(0, var(--from, 10px), 0); }
  }

  @media (prefers-reduced-motion: reduce) {
    .content { animation-name: page-settle; }
    .content.content-behind { transform: none; }
    .page-wrapper > :global(* > *) { animation: none !important; }
  }

  /* One place for everything the app says on its own: bottom center of the page. */
  .notices {
    position: absolute;
    z-index: 140;
    bottom: calc(var(--mobile-nav-h) + 16px);
    left: var(--sidebar-w);
    right: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: 0 16px;
    pointer-events: none;
  }
  .notices.notices-full { left: 0; }
  .app[data-keyboard='open'] .notices { bottom: 12px; }

  .notice {
    width: max-content;
    max-width: min(560px, 100%);
    background: var(--bg-elev);
    border-radius: var(--r-md);
    box-shadow: var(--shadow-popover);
    pointer-events: auto;
  }
  .notice :global(.callout-main) { flex-basis: auto; }
  .notice :global(.callout:not(:has(.callout-action))) { flex-wrap: nowrap; }

  @media (max-width: 720px) {
    .app { --sidebar-w: 58px; }
  }
</style>
