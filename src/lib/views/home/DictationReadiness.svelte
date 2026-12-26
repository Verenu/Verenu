<script lang="ts">
  import { refreshAppleIntelligence } from '../../appleIntelligence.svelte';
  import { onMount } from 'svelte';
  import { invoke, listen, type LocalSttModelInfo, type LocalLlmModelInfo, type LocalLlmRuntimeInfo } from '../../tauri';
  import { appStore } from '../../stores';
  import { dictationReadiness, hasCleanupIntensityOverride, hasCloudSpeechCandidate, hasReachableOffCleanupOverride, hasReadyOfflineSpeech, readinessModel, type ReadinessCustomProvider, type ReadinessIssue, type ReadinessInput } from '../../dictationReadiness';
  import { openSetupSettings } from '../../settingsNavigation';
  import Callout from '../../components/Callout.svelte';
  import Icon from '../../components/Icon.svelte';
  import type { AppMapping } from '../../appMappings';
  import type { Context, ContextTarget, ContextWebsiteTarget, ContextSubApp } from '../../stores';
  import { listenForHomeReadinessSyncChanges } from './readinessSync';

  let { suspended = false, onchange }: {
    /** Something more urgent is on screen, so keep checking but show nothing. */
    suspended?: boolean;
    /** True while speech recognition cannot run. A cleanup problem alone does not block dictation. */
    onchange: (blocked: boolean) => void;
  } = $props();
  let issues = $state<ReadinessIssue[]>([]);
  let checking = $state(true);
  let failed = $state(false);
  let cloudSpeechConfigured = $state(false);
  let offlineSpeechReady = $state(false);
  let sequence = 0;
  let mounted = false;
  let refreshTimer: ReturnType<typeof setTimeout> | null = null;
  // The check normally finishes well inside a second. Showing its notice at once made the page
  // jump on every visit, so it only appears when the check is unusually slow.
  const SLOW_CHECK_MS = 2500;
  let slowCheck = $state(false);

  const connectionWarning = $derived(
    !checking && !failed && !issues.some(issue => issue.task === 'transcription') &&
    cloudSpeechConfigured && !offlineSpeechReady && !appStore.isOnline,
  );

  async function refresh(isOnline = appStore.isOnline) {
    const current = ++sequence;
    try {
      const setting = <T,>(key: string) => invoke<T | null>('get_setting', { key });
      const [
        contexts, targets, websites, subApps, appMappings, speech, cleanup, speechProvider, cleanupProvider, legacySpeech, legacyCleanup,
        speechFallbacks, cleanupFallbacks, enabled, intensity, dualTranscriptionEnabled, keys, customProviders,
        speechModels, cleanupModels, engine,
        appleIntelligence,
      ] = await Promise.all([
        invoke<Pick<Context, 'id' | 'is_everywhere' | 'cleanup_intensity'>[]>('get_contexts'),
        invoke<ContextTarget[]>('get_context_targets', { contextId: null }),
        invoke<ContextWebsiteTarget[]>('get_context_websites', { contextId: null }),
        invoke<ContextSubApp[]>('get_sub_apps'),
        setting<AppMapping[]>('app_mappings'),
        setting<string>('transcription_default_model'),
        setting<string>('cleanup_default_model'),
        setting<string>('transcription_provider'),
        setting<string>('cleanup_provider'),
        setting<string>('transcription_model'),
        setting<string>('cleanup_model'),
        setting<string[]>('transcription_fallback_models'),
        setting<string[]>('cleanup_fallback_models'),
        setting<boolean>('cleanup_enabled'),
        setting<string>('cleanup_intensity'),
        setting<boolean>('dual_transcription_enabled'),
        invoke<Record<string, boolean>>('get_api_key_status'),
        setting<ReadinessCustomProvider[]>('custom_providers'),
        invoke<LocalSttModelInfo[]>('list_local_stt_models'),
        invoke<LocalLlmModelInfo[]>('list_local_llm_models'),
        invoke<LocalLlmRuntimeInfo>('get_local_llm_runtime_info'),
        refreshAppleIntelligence(),
      ]);
      if (!mounted || current !== sequence) return;
      const cleanupAssignments = [...(targets ?? []), ...(websites ?? []), ...(subApps ?? [])];
      const input: ReadinessInput = {
        transcriptionModel: readinessModel('transcription', speech, legacySpeech, speechProvider),
        cleanupModel: readinessModel('cleanup', cleanup, legacyCleanup, cleanupProvider),
        transcriptionFallbacks: speechFallbacks ?? [],
        cleanupFallbacks: cleanupFallbacks ?? [],
        cleanupEnabled: enabled ?? true,
        cleanupIntensity: intensity,
        cleanupIntensityOverrideMayBeUsed: hasCleanupIntensityOverride(contexts ?? [], appMappings ?? [], cleanupAssignments),
        cleanupOffContextMayBeUsed: hasReachableOffCleanupOverride(contexts ?? [], appMappings ?? [], cleanupAssignments),
        dualTranscriptionEnabled: dualTranscriptionEnabled ?? false,
        isOnline,
        keys,
        customProviders: customProviders ?? [],
        speechModels,
        cleanupModels,
        cleanupEngineInstalled: engine.installed,
        appleIntelligence,
      };
      issues = dictationReadiness(input);
      cloudSpeechConfigured = hasCloudSpeechCandidate(input);
      offlineSpeechReady = hasReadyOfflineSpeech(input);
      failed = false;
    } catch {
      if (!mounted || current !== sequence) return;
      failed = true;
    }
    checking = false;
  }

  $effect(() => {
    const isOnline = appStore.isOnline;
    if (!appStore.settingsOpen && mounted) void refresh(isOnline);
  });
  $effect(() => {
    // While the first check runs, Home keeps the state it remembered from the last visit.
    if (!checking) onchange(failed || connectionWarning || issues.some(issue => issue.task === 'transcription'));
  });

  onMount(() => {
    mounted = true;
    void refresh();
    const slowTimer = setTimeout(() => { slowCheck = true; }, SLOW_CHECK_MS);
    const browserEvents = ['focus', 'verenu:api-key-saved', 'verenu:api-key-deleted', 'verenu:setting-saved', 'verenu:context-saved'];
    const update = () => {
      if (refreshTimer) clearTimeout(refreshTimer);
      refreshTimer = setTimeout(() => {
        refreshTimer = null;
        void refresh();
      }, 60);
    };
    browserEvents.forEach(event => window.addEventListener(event, update));
    const unlisteners: (() => void)[] = [];
    const events = [
      'verenu:settings-imported',
      'local-stt-model-download-complete',
      'local-stt-model-deleted',
      'local-llm-model-download-complete',
      'local-llm-model-deleted',
      'local-llm-runtime-download-complete',
      'local-llm-runtime-deleted',
    ];
    for (const event of events) {
      void listen(event, update).then(stop => {
        if (mounted) unlisteners.push(stop);
        else stop();
      });
    }
    unlisteners.push(listenForHomeReadinessSyncChanges(
      (eventName, handler) => listen<{ tables?: string[] }>(eventName, handler),
      update,
    ));
    return () => {
      mounted = false;
      sequence++;
      clearTimeout(slowTimer);
      if (refreshTimer) clearTimeout(refreshTimer);
      browserEvents.forEach(event => window.removeEventListener(event, update));
      unlisteners.forEach(stop => stop());
    };
  });
</script>

{#if !suspended && ((checking && slowCheck) || failed || issues.length || connectionWarning)}
  <div class="readiness-notice">
    {#if checking}
      <Callout severity="info">Checking dictation setup…</Callout>
    {:else if failed}
      <Callout
        severity="warning"
        title="Could not check dictation setup"
        action={{ label: 'Open model settings', onclick: () => openSetupSettings('models') }}
        secondaryAction={{ label: 'Check again', onclick: () => refresh() }}
      >Verenu could not read this device's providers and models.</Callout>
    {:else if issues.length}
      {@const next = issues[0]}
      <!-- One thing to do at a time. The rest is named so it is not a surprise. -->
      <section class="ui-card next-step">
        <span class="next-icon"><Icon name={next.section === 'keys' ? 'key' : 'download'} size={18} /></span>
        <div class="next-text">
          <h2>{next.task === 'transcription' ? 'Finish dictation setup' : 'Cleanup is not ready'}</h2>
          <p>{next.message}</p>
          {#if next.task === 'cleanup'}
            <p class="next-later">Dictation still works. Your words are pasted as you said them.</p>
          {/if}
          {#each issues.slice(1) as issue}
            <p class="next-later">{issue.message}</p>
          {/each}
        </div>
        <button type="button" class={next.task === 'transcription' ? 'btn-primary' : 'btn-ghost'} onclick={() => openSetupSettings(next.section)}>{next.action}</button>
      </section>
    {:else if connectionWarning}
      <Callout
        severity="warning"
        title="You are offline"
        action={{ label: 'Open model settings', onclick: () => openSetupSettings('models') }}
      >Cloud speech recognition needs a connection. Reconnect, or choose a speech model that runs on this device.</Callout>
    {/if}
  </div>
{/if}

<style>
  .next-step {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    align-items: center;
    gap: 12px 16px;
    padding: 18px 20px;
  }
  .next-icon {
    display: grid;
    place-items: center;
    align-self: start;
    width: 36px;
    height: 36px;
    border-radius: var(--r-sm);
    background: var(--paper-2);
    color: var(--ink-soft);
  }
  h2 { margin: 0; color: var(--ink); font-size: var(--fs-lead); font-weight: 600; letter-spacing: -0.01em; line-height: 1.35; }
  p { margin: 2px 0 0; color: var(--ink-soft); font-size: 13px; line-height: 1.5; overflow-wrap: anywhere; }
  .next-later { color: var(--ink-mute); font-size: var(--fs-small); }

  @media (max-width: 560px) {
    .next-step { grid-template-columns: auto minmax(0, 1fr); padding: 16px; }
    .next-step button { grid-column: 1 / -1; }
  }
</style>
