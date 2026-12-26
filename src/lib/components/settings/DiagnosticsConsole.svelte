<script lang="ts">
  import { onMount } from 'svelte';
  import { fade } from 'svelte/transition';
  import { openSetupSettings } from '../../settingsNavigation';
  import { settingsSearchNavigation } from '../../settingsSearch.svelte';
  import { invoke, listen } from '../../tauri';
  import { MOTION_MS, motionMs } from '../../motion';
  import { frontendIpcActivity, type DiagnosticsSnapshot, type StructuredLogEntry } from '../../diagnostics';
  import { buildReport, clockTime, formatTrace, type FindingView } from '../../diagnosticsInsights';
  import { readDiagnostics, scrubReport, type ProblemAction, type Run } from '../../diagnosticsProblems';
  import Icon from '../Icon.svelte';
  import Tabs from '../Tabs.svelte';
  import BenchmarkView from '../developer/BenchmarkView.svelte';
  import DictationsView from '../developer/DictationsView.svelte';
  import LogsView from '../developer/LogsView.svelte';
  import OverviewView from '../developer/OverviewView.svelte';
  import ResourcesView from '../developer/ResourcesView.svelte';
  import SettingsView from '../developer/SettingsView.svelte';

  type View = 'overview' | 'dictations' | 'logs' | 'resources' | 'benchmark' | 'settings';

  const emptySnapshot: DiagnosticsSnapshot = {
    generated_at_ms: 0, profiler_enabled: false, profiling_recording: false,
    current_resource: null, resource_samples: [], latest_failures: [], failure_groups: [],
    active_pipelines: [], recent_pipelines: [], logs: [], operations: [], runtime: {},
    health: { initialized: false, profiler_enabled: false, retained_log_count: 0, retained_failure_count: 0,
      retained_trace_count: 0, retained_operation_count: 0, retained_resource_sample_count: 0,
      active_trace_count: 0, active_span_count: 0, total_logs_recorded: 0, total_failures_recorded: 0,
      total_traces_started: 0, total_traces_completed: 0, total_operations_recorded: 0,
      dropped_logs: 0, dropped_failures: 0, dropped_traces: 0, dropped_spans: 0,
      dropped_resource_samples: 0, collector_samples: 0, collector_duration_us_total: 0 },
  };

  let view = $state<View>('overview');
  let snapshot = $state.raw<DiagnosticsSnapshot>(emptySnapshot);
  let frontendMetrics = $state.raw(frontendIpcActivity.snapshot());
  let keepMeasuring = $state(false);
  let selectedRun = $state<string | null>(null);
  let logQuery = $state('');
  let logLevel = $state('all');
  let logSubsystem = $state('all');
  let logSpan = $state<{ id: string; label: string; from: number; to: number } | null>(null);
  let status = $state('');
  let statusTimer: ReturnType<typeof setTimeout> | null = null;
  let refreshRunning = false;
  let pollTimer: ReturnType<typeof setTimeout> | null = null;
  let refreshSoon: ReturnType<typeof setTimeout> | null = null;

  const now = $derived(snapshot.generated_at_ms || Date.now());
  const read = $derived(readDiagnostics(snapshot, frontendMetrics, now));
  const problemCount = $derived(read.problems.filter((problem) => problem.current).length);
  const audioActive = $derived(snapshot.runtime.audio?.active === true);
  const pipelineActive = $derived(snapshot.active_pipelines.length > 0);
  const tabs = $derived<{ value: View; label: string; count?: number; alert?: boolean }[]>([
    { value: 'overview', label: 'Overview', ...(problemCount ? { count: problemCount, alert: true } : {}) },
    { value: 'dictations', label: 'Dictations' }, { value: 'logs', label: 'Logs' }, { value: 'resources', label: 'Resources' },
    { value: 'benchmark', label: 'Benchmark' }, { value: 'settings', label: 'Developer Settings' },
  ]);

  // Settings search names a place on one of the tabs, so show that tab before the page looks for it.
  const TARGET_VIEW: Record<string, View> = {
    'developer-benchmark': 'benchmark', 'developer-download-logs': 'overview', 'developer-latest-failures': 'overview', 'developer-overview': 'overview',
    'developer-pipeline': 'dictations', 'developer-log-stream': 'logs', 'developer-resources': 'resources',
  };
  $effect(() => {
    const request = settingsSearchNavigation.request;
    if (request?.section === 'developer') view = TARGET_VIEW[request.target] ?? 'settings';
  });

  function say(message: string) {
    status = message;
    if (statusTimer) clearTimeout(statusTimer);
    statusTimer = setTimeout(() => (status = ''), 5000);
  }

  /** Everything that leaves this page goes through the scrub, whichever button copied it. */
  async function copy(text: string, what: string) {
    try { await navigator.clipboard.writeText(scrubReport(text)); say(what); }
    catch { say('Could not use the clipboard.'); }
  }

  async function refresh() {
    if (refreshRunning || (typeof document !== 'undefined' && document.visibilityState !== 'visible')) return;
    refreshRunning = true;
    try {
      snapshot = await invoke<DiagnosticsSnapshot>('get_diagnostics_snapshot');
      frontendMetrics = frontendIpcActivity.snapshot();
    } catch (error) {
      say(`Could not read diagnostics: ${String(error).slice(0, 140)}`);
    } finally { refreshRunning = false; }
  }

  async function setKeepMeasuring(on: boolean) {
    keepMeasuring = on;
    await invoke('set_diagnostics_profiling', { enabled: on }).catch(() => { keepMeasuring = !on; });
    void refresh();
  }

  async function download(format: 'json' | 'text') {
    try { say(`Saved ${await invoke<string>('download_diagnostics_bundle', { format })}`); }
    catch (error) { say(`Export failed: ${String(error).slice(0, 140)}`); }
  }

  async function clearDiagnostics() {
    await invoke('clear_diagnostics').then(() => { say('Diagnostics cleared.'); void refresh(); }).catch((error) => say(`Could not clear: ${String(error).slice(0, 120)}`));
  }

  const copyReport = () => copy(buildReport(snapshot, frontendMetrics, read.findings, { verdict: `${read.verdict.title}. ${read.verdict.detail}`, problems: read.problems }), 'Report copied without keys, file paths, or quoted text. Read it before you share it.');
  function openRun(id: string) { selectedRun = id; view = 'dictations'; }
  function openLogs(run: Run) {
    logSpan = { id: run.id, label: clockTime(run.startedAt), from: run.startedAt, to: (run.trace.ended_at_ms ?? Date.now()) + 1_500 };
    logLevel = 'all'; logQuery = ''; logSubsystem = 'all'; view = 'logs';
  }
  function act(action: ProblemAction) {
    if (action.type === 'settings') openSetupSettings(action.section);
    else if (action.type === 'run') openRun(action.id);
    else if (action.type === 'resources') view = 'resources';
    else { logSpan = null; logQuery = action.query; logLevel = 'problems'; logSubsystem = 'all'; view = 'logs'; }
  }
  function navigate(next: FindingView) { view = next; }

  onMount(() => {
    let active = true;
    const IDLE_POLL_MS = 2_500;
    const ACTIVE_POLL_MS = 250;
    let unlisten: (() => void) | null = null;
    const onVisibility = () => { if (document.visibilityState === 'visible') void refresh(); };

    async function tick() {
      if (active) await refresh();
      if (active) pollTimer = setTimeout(tick, audioActive || pipelineActive ? ACTIVE_POLL_MS : IDLE_POLL_MS);
    }

    void invoke('subscribe_log_stream').catch(() => {});
    void invoke('set_diagnostics_monitoring', { enabled: true }).then(() => refresh()).catch(() => {});
    pollTimer = setTimeout(tick, IDLE_POLL_MS);
    document.addEventListener('visibilitychange', onVisibility);
    listen<StructuredLogEntry>('verenu:diagnostics', (event) => {
      snapshot = { ...snapshot, logs: [...snapshot.logs.slice(-999), event.payload] };
      if (!refreshSoon) refreshSoon = setTimeout(() => { refreshSoon = null; void refresh(); }, 600);
    }).then((fn) => { if (active) unlisten = fn; else fn(); }).catch(() => {});

    return () => {
      active = false;
      if (pollTimer) clearTimeout(pollTimer);
      if (refreshSoon) clearTimeout(refreshSoon);
      if (statusTimer) clearTimeout(statusTimer);
      document.removeEventListener('visibilitychange', onVisibility);
      unlisten?.();
      void invoke('unsubscribe_log_stream').catch(() => {});
      if (!keepMeasuring) void invoke('set_diagnostics_monitoring', { enabled: false }).catch(() => {});
    };
  });
</script>

<section class="diagnostics-console" aria-label="Developer diagnostics">
  <div class="head">
    <div>
      <h2 class="settings-h">Developer</h2>
      <p class="settings-lede">What is going wrong, how long each dictation takes, and a report you can share.</p>
    </div>
    <button type="button" class="btn-primary btn-compact copy" onclick={() => void copyReport()}><Icon name="copy" size={14} />Copy report</button>
  </div>

  <Tabs value={view} {tabs} label="Diagnostics views" onchange={(next) => (view = next)} controls="developer-view" />
  <div class="status-line" role="status">{#if status}<span class="export-status" in:fade={{ duration: motionMs(MOTION_MS.fast) }}>{status}</span>{/if}</div>

  <div id="developer-view" role="tabpanel" aria-label={tabs.find((tab) => tab.value === view)?.label}>
    {#key view}
      <div in:fade={{ duration: motionMs(MOTION_MS.fast) }}>
        {#if view === 'overview'}
          <OverviewView view={read} {now} onaction={act} onrun={openRun} onnavigate={navigate} ondownload={(format) => void download(format)} onclear={() => void clearDiagnostics()} />
        {:else if view === 'dictations'}
          <DictationsView runs={read.runs} audio={snapshot.runtime.audio ?? null} selected={selectedRun} onselect={(id) => (selectedRun = id)} onlogs={openLogs} oncopy={(run) => void copy(formatTrace(run.trace), 'Timing copied.')} />
        {:else if view === 'logs'}
          <LogsView logs={snapshot.logs} bind:query={logQuery} bind:level={logLevel} bind:subsystem={logSubsystem} bind:span={logSpan} oncopy={(text, what) => void copy(text, what)} />
        {:else if view === 'resources'}
          <ResourcesView {snapshot} frontend={frontendMetrics} {keepMeasuring} onkeep={(on) => void setKeepMeasuring(on)} />
        {:else if view === 'benchmark'}
          <BenchmarkView />
        {:else}
          <SettingsView />
        {/if}
      </div>
    {/key}
  </div>
</section>

<style>
  .head { align-items: flex-start; display: flex; gap: 16px; justify-content: space-between; }
  .head > div { min-width: 0; }
  /* The phone header already says "Developer", so there is no heading for the lede to tuck under. */
  :global(.app[data-compact-nav='true']) .head .settings-lede { margin-top: 0; }
  :global(.app[data-compact-nav='true']) .head { gap: 12px; }
  .copy { align-items: center; display: inline-flex; flex: 0 0 auto; gap: 7px; }
  .status-line { align-items: center; color: var(--ink-soft); display: flex; font-size: var(--fs-small); line-height: 1.4; min-height: 24px; overflow-wrap: anywhere; padding: 4px 0; }
  .status-line > span { min-width: 0; }
</style>
