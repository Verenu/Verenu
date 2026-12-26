<script lang="ts">
  import { onMount } from 'svelte';
  import { listen } from '../../tauri';
  import { appStore } from '../../stores';
  import { dictationReadiness, hasCloudSpeechCandidate, hasReadyOfflineSpeech, type ReadinessIssue } from '../../dictationReadiness';
  import { loadReadinessInput } from '../../readinessInput';
  import { openSetupSettings } from '../../settingsNavigation';
  import Callout from '../../components/Callout.svelte';
  import { listenForHomeReadinessSyncChanges } from './readinessSync';

  let { onchange }: { onchange: (incomplete: boolean) => void } = $props();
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
      const input = await loadReadinessInput(isOnline);
      if (!mounted || current !== sequence) return;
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
    if (!checking) onchange(failed || issues.length > 0 || connectionWarning);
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

{#if (checking && slowCheck) || failed || issues.length || connectionWarning}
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
    {:else}
      {#each issues as issue}
        <Callout severity="warning" action={{ label: issue.action, onclick: () => openSetupSettings(issue.section) }}>{issue.message}</Callout>
      {/each}
      {#if connectionWarning}
        <Callout
          severity="warning"
          title="You are offline"
          action={{ label: 'Open model settings', onclick: () => openSetupSettings('models') }}
        >Cloud speech recognition needs a connection. Reconnect or choose installed local speech or a ready custom endpoint.</Callout>
      {/if}
    {/if}
  </div>
{/if}

<style>
  .readiness-notice { display: flex; flex-direction: column; gap: 8px; margin-bottom: 16px; }
</style>
