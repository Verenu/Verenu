import { formatDuration, type DiagnosticsSnapshot, type FailureEvent, type FrontendIpcMetric, type PipelineTrace, type SpanRecord } from './diagnostics';
import { analyze, type Finding } from './diagnosticsInsights';
import { classifyIpcError, fixLabelForKind, settingsSectionForKind, type ErrorKind } from './errors';
import type { SettingsSectionId } from './settingsSections';

export type StageId = 'record' | 'transcribe' | 'cleanup' | 'insert';
export type StageState = 'ok' | 'slow' | 'failed' | 'running' | 'waiting' | 'skipped' | 'not-reached';
export type RunResult = 'ok' | 'partial' | 'failed' | 'stopped' | 'running';

export interface RunStage {
  id: StageId;
  label: string;
  ms: number | null;
  state: StageState;
  /** Provider and model, when the backend recorded them. */
  by: string;
}

export interface Run {
  id: string;
  startedAt: number;
  totalMs: number | null;
  result: RunResult;
  /** One or two words for the end of the row. */
  resultLabel: string;
  stages: RunStage[];
  slow: RunStage | null;
  /** What went wrong, as the app reported it. */
  error: string;
  kind: ErrorKind | null;
  trace: PipelineTrace;
}

export type ProblemAction =
  | { type: 'settings'; section: SettingsSectionId; label: string }
  | { type: 'run'; id: string; label: string }
  | { type: 'logs'; query: string; label: string }
  | { type: 'resources'; label: string };

export interface Problem {
  id: string;
  severity: 'bad' | 'warn';
  title: string;
  /** The real error, or the measurement that crossed a line. */
  error: string;
  cause: string;
  count: number;
  lastSeen: number;
  /** Newest first. */
  times: number[];
  /** False once the same thing worked again. */
  current: boolean;
  /** A dictation has worked since. */
  fixed: boolean;
  dictation: boolean;
  action: ProblemAction;
}

export interface Verdict {
  tone: 'waiting' | 'ok' | 'warn' | 'bad';
  title: string;
  detail: string;
}

export const STAGE_ORDER: readonly { id: StageId; label: string; spans: readonly string[] }[] = [
  { id: 'record', label: 'Record', spans: ['capture', 'context', 'vad'] },
  { id: 'transcribe', label: 'Transcribe', spans: ['transcription'] },
  { id: 'cleanup', label: 'Clean up', spans: ['cleanup'] },
  { id: 'insert', label: 'Insert', spans: ['injection'] },
];

/** The person stopped, or there was nothing to write down. Nothing is broken. */
const NOT_A_FAULT: ReadonlySet<ErrorKind> = new Set(['already-recording', 'too-short', 'too-quiet', 'no-speech', 'nothing-transcribed', 'retry-expired', 'consent-required']);
const NOTHING_HEARD: ReadonlySet<ErrorKind> = new Set(['too-short', 'too-quiet', 'no-speech', 'nothing-transcribed']);
const PROVIDER_KINDS: ReadonlySet<ErrorKind> = new Set(['auth-401', 'quota', 'missing-key', 'timeout', 'network', 'provider-unavailable', 'provider-response', 'model-unavailable']);

const PROVIDERS: [RegExp, string][] = [
  [/groq/i, 'Groq'], [/openrouter/i, 'OpenRouter'], [/openai/i, 'OpenAI'], [/gemini|google/i, 'Gemini'], [/assemblyai/i, 'AssemblyAI'], [/\bxai\b/i, 'xAI'],
];

/** A slow stage must be slow for this person, not merely the largest part of a quick dictation. */
const SLOW_MS = 3_000;
const SLOW_RATIO = 2.5;
const LOG_LAG_MS = 1_500;
const SAME_EVENT_MS = 2_000;

function median(values: readonly number[]): number | null {
  if (!values.length) return null;
  const sorted = [...values].sort((a, b) => a - b);
  const middle = sorted.length >> 1;
  return sorted.length % 2 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
}

const spanEnd = (trace: PipelineTrace) => trace.ended_at_ms ?? Number.POSITIVE_INFINITY;
const stageOf = (span: SpanRecord): StageId | null => STAGE_ORDER.find((stage) => stage.spans.includes(span.stage ?? ''))?.id ?? null;

/** Drop the wrapper the pipeline puts around an error, so the same fault reads the same everywhere. */
export function plainError(cause: string): string {
  return cause
    .replace(/^pipeline(?: error)?:\s*/i, '')
    .replace(/^inject:\s*/i, '')
    .replace(/\bgen=\d+\s*/g, '')
    .replace(/^[a-z ]+ failed\b.*?\berror=/i, '')
    .replace(/^(?:cleanup|transcription) failed:\s*/i, '')
    .replace(/^error=/i, '')
    .replace(/\s{2,}/g, ' ')
    .trim();
}

function providerIn(...texts: (string | null | undefined)[]): string {
  const text = texts.filter(Boolean).join(' ');
  return PROVIDERS.find(([pattern]) => pattern.test(text))?.[1] ?? '';
}

function stageInText(text: string): StageId | null {
  if (/inject|paste|insert/i.test(text)) return 'insert';
  if (/clean ?up/i.test(text)) return 'cleanup';
  if (/transcri/i.test(text)) return 'transcribe';
  if (/microphone|recording|audio/i.test(text)) return 'record';
  return null;
}

/** Local models and providers arrive as `groq/whisper/transcription` or `primary=a;fallback=b`. */
function servedBy(spans: readonly SpanRecord[]): string {
  const span = [...spans].reverse().find((item) => item.provider || item.model);
  if (!span) return '';
  const provider = (span.provider ?? '').replace(/^primary=/, '').split(';')[0];
  return [provider, span.model].filter((part) => part && !provider.includes(`/${part}`) || part === provider).join(' ').trim();
}

const isDictationEvent = (event: Pick<FailureEvent, 'cause' | 'subsystem'>) => /^(pipeline|inject)\b/i.test(event.cause) || /pipeline/i.test(event.subsystem);

/** Every recorded dictation, newest first, with its four stages and what went wrong. */
export function buildRuns(snapshot: DiagnosticsSnapshot): Run[] {
  const traces = [...snapshot.active_pipelines, ...[...snapshot.recent_pipelines].reverse()]
    .filter((trace, index, all) => all.findIndex((other) => other.trace_id === trace.trace_id) === index)
    .sort((a, b) => b.started_at_ms - a.started_at_ms);
  const samples = new Map<StageId, number[]>();
  const measured = traces.map((trace) => {
    const stages = STAGE_ORDER.map((stage) => {
      const spans = trace.spans.filter((span) => stage.spans.includes(span.stage ?? ''));
      const done = spans.filter((span) => span.duration_ms != null);
      return { stage, spans, ms: done.length ? done.reduce((sum, span) => sum + (span.duration_ms ?? 0), 0) : null };
    });
    if (trace.outcome === 'success') for (const { stage, ms } of stages) if (ms != null) samples.set(stage.id, [...(samples.get(stage.id) ?? []), ms]);
    return { trace, stages };
  });

  return measured.map(({ trace, stages }) => {
    const from = trace.started_at_ms;
    const to = spanEnd(trace) + LOG_LAG_MS;
    const during = (time: number) => time >= from && time <= to;
    const events = snapshot.latest_failures.filter((item) => item.trace_id === trace.trace_id || (during(item.timestamp_ms) && isDictationEvent(item)));
    const event = events.find((item) => classifyIpcError(plainError(item.cause)).kind !== 'unknown') ?? events[0];
    const error = event ? plainError(event.cause) : '';
    const kind = error ? classifyIpcError(error).kind : null;
    const running = trace.ended_at_ms == null;
    const failedTrace = !running && trace.outcome !== 'success';
    const cancelled = failedTrace && snapshot.logs.some((entry) => /pipeline: cancelled/i.test(entry.message) && during(entry.timestamp_ms));
    const heardNothing = kind !== null && NOTHING_HEARD.has(kind);

    let result: RunResult = 'ok';
    if (running) result = 'running';
    else if (failedTrace) result = cancelled || heardNothing || !error ? 'stopped' : 'failed';
    else if (error && !heardNothing) result = 'partial';

    const last = trace.spans[trace.spans.length - 1];
    const brokenSpan = [...trace.spans].reverse().find((span) => span.outcome === 'failure' || span.outcome === 'cancelled');
    const broken = result === 'failed' || result === 'partial'
      ? stageInText(event?.cause ?? '') ?? (brokenSpan && stageOf(brokenSpan)) ?? (last && stageOf(last)) ?? 'record'
      : null;
    const brokenIndex = STAGE_ORDER.findIndex((stage) => stage.id === broken);

    const views = stages.map(({ stage, spans, ms }, index): RunStage => {
      const usual = samples.get(stage.id) ?? [];
      const typical = usual.length >= 4 ? median(usual) : null;
      let state: StageState = 'ok';
      if (stage.id === broken) state = 'failed';
      else if (spans.some((span) => span.outcome === 'running' && span.ended_at_ms == null)) state = 'running';
      else if (!spans.length && running) state = 'waiting';
      else if (!spans.length) state = result === 'failed' ? (index > brokenIndex ? 'not-reached' : 'skipped') : result === 'ok' || result === 'partial' ? 'skipped' : 'not-reached';
      else if (ms != null && (ms >= SLOW_MS || (typical != null && ms >= 1_500 && ms >= typical * SLOW_RATIO))) state = 'slow';
      return { id: stage.id, label: stage.label, ms, state, by: servedBy(spans) };
    });
    const slow = views.filter((stage) => stage.state === 'slow').sort((a, b) => (b.ms ?? 0) - (a.ms ?? 0))[0] ?? null;

    const resultLabel = {
      running: 'Running',
      ok: slow ? 'Slow' : 'Done',
      partial: broken === 'insert' ? 'Not inserted' : broken === 'cleanup' ? 'Not cleaned up' : 'With an error',
      failed: 'Failed',
      stopped: cancelled ? 'Cancelled' : heardNothing ? 'No speech' : 'Stopped',
    }[result];
    return { id: trace.trace_id, startedAt: from, totalMs: trace.duration_ms ?? null, result, resultLabel, stages: views, slow, error, kind, trace };
  });
}

/** What a usual dictation costs, from the ones that worked. */
export function typicalRun(runs: readonly Run[]): { total: number; stages: Record<StageId, number | null>; count: number } | null {
  const good = runs.filter((run) => run.result === 'ok' && run.totalMs != null);
  const total = median(good.map((run) => run.totalMs!));
  if (total === null) return null;
  const stages = Object.fromEntries(STAGE_ORDER.map((stage) => [
    stage.id, median(good.flatMap((run) => run.stages.find((item) => item.id === stage.id)?.ms ?? [])),
  ])) as Record<StageId, number | null>;
  return { total, stages, count: good.length };
}

const STAGE_FAILED: Record<StageId, string> = {
  record: 'Recording fails', transcribe: 'Transcription fails', cleanup: 'Cleanup fails', insert: 'Text is not inserted',
};

function titleFor(kind: ErrorKind, provider: string, stage: StageId | null, subsystem: string): string {
  const who = provider || 'The provider';
  switch (kind) {
    case 'auth-401': return `${who} rejects the API key`;
    case 'quota': return `${who} has reached its request limit`;
    case 'missing-key': return provider ? `No API key for ${provider}` : 'An API key is missing';
    case 'timeout': return `${provider || 'The service'} takes too long to answer`;
    case 'network': return `Verenu cannot connect to ${provider || 'the service'}`;
    case 'provider-unavailable': return `${who} is not available`;
    case 'provider-response': return `${who} did not return a usable result`;
    case 'model-unavailable': return 'The chosen model is not available';
    case 'no-backend': return 'No speech model is set up';
    case 'local-model-missing': return 'The local model is not downloaded';
    case 'local-runtime': return 'Local cleanup cannot start';
    case 'model-download': return 'A model download failed';
    case 'mic-permission': return 'Verenu may not use the microphone';
    case 'accessibility-permission': return 'Verenu may not insert text';
    case 'mic-unavailable': return 'No microphone is connected';
    case 'mic-busy': return 'The microphone is in use by another app';
    case 'audio-device': return 'The microphone could not be opened';
    case 'recording-interrupted': return 'A recording was interrupted';
    case 'recording-too-large': return 'A recording was too long for the provider';
    case 'storage-full': return 'Storage is full';
    case 'database': return 'Local data could not be read or saved';
    case 'credential-store': return 'Secure key storage is not available';
    case 'clipboard': return 'The clipboard could not be used';
    case 'hotkey': return 'The shortcut could not be registered';
    case 'sync-connection': return 'Sync cannot reach a device';
    case 'sync-protocol': return 'Two devices could not agree on a secure sync';
    case 'file-permission': return 'Verenu may not open a file';
    case 'file-missing': return 'A file is missing';
    default: return stage ? STAGE_FAILED[stage] : `Something failed in ${subsystem || 'the app'}`;
  }
}

const readableSubsystem = (value: string) => value.replace(/^verenu::/, '').replace(/::/g, ' ').replace(/_/g, ' ').replace(/^tauri$/, 'the app');

/** Failures grouped by cause, one entry per thing to fix, with the most urgent first. */
export function buildProblems(snapshot: DiagnosticsSnapshot, runs: readonly Run[], findings: readonly Finding[], now: number): Problem[] {
  interface Bucket { kind: ErrorKind; provider: string; stage: StageId | null; subsystem: string; error: string; times: number[]; recorded: number; dictation: boolean; operation: string }
  const buckets = new Map<string, Bucket>();
  const add = (source: { cause: string; subsystem: string; operation?: string | null; provider?: string | null; model?: string | null }, times: number[], recorded: number) => {
    const error = plainError(source.cause);
    const { kind } = classifyIpcError(error);
    const provider = PROVIDER_KINDS.has(kind) ? providerIn(source.provider, error) : '';
    const dictation = isDictationEvent(source);
    const stage = stageInText(`${source.cause} ${source.operation ?? ''}`);
    const key = kind === 'unknown' ? `${stage ?? source.subsystem}:${error.toLowerCase().replace(/\d+/g, '#').slice(0, 90)}` : `${kind}:${provider}`;
    const bucket = buckets.get(key) ?? { kind, provider, stage, subsystem: readableSubsystem(source.subsystem), error, times: [], recorded: 0, dictation, operation: source.operation ?? '' };
    // The longest wording usually carries the status code or the reason.
    if (error.length > bucket.error.length) bucket.error = error;
    bucket.stage ??= stage;
    bucket.dictation ||= dictation;
    bucket.times.push(...times);
    bucket.recorded = Math.max(bucket.recorded, recorded);
    buckets.set(key, bucket);
  };
  for (const event of snapshot.latest_failures) add(event, [event.timestamp_ms], 0);
  for (const group of snapshot.failure_groups) add({ ...group, cause: group.representative_cause }, [group.last_seen_ms], group.count);

  // The pipeline logs the raw error and then its own wording of it. Keep the one that names a cause.
  const named = [...buckets.values()].filter((bucket) => bucket.dictation && bucket.kind !== 'unknown').flatMap((bucket) => bucket.times);
  for (const [key, bucket] of buckets) {
    if (bucket.dictation && bucket.kind === 'unknown' && bucket.times.every((time) => named.some((other) => Math.abs(other - time) <= SAME_EVENT_MS))) buckets.delete(key);
  }

  const problems: Problem[] = [];
  for (const [key, bucket] of buckets) {
    // One failed dictation is logged by several layers within moments. Count it once.
    const times = [...bucket.times].sort((a, b) => b - a).filter((time, index, all) => index === 0 || all[index - 1] - time > SAME_EVENT_MS);
    const count = Math.max(times.length, bucket.recorded);
    const heardNothing = NOTHING_HEARD.has(bucket.kind);
    if (NOT_A_FAULT.has(bucket.kind) && !(heardNothing && count >= 3)) continue;
    const lastSeen = times[0];
    const workedSince = runs.some((run) => run.startedAt > lastSeen && run.result === 'ok');
    const brokenRun = runs.find((run) => run.error && times.some((time) => time >= run.startedAt && time <= spanEnd(run.trace) + LOG_LAG_MS));
    const section = settingsSectionForKind(bucket.kind);
    const message = classifyIpcError(bucket.error).message;
    problems.push({
      id: key,
      severity: heardNothing ? 'warn' : 'bad',
      title: heardNothing ? 'The microphone picks up no speech' : titleFor(bucket.kind, bucket.provider, bucket.stage, bucket.subsystem),
      error: bucket.error,
      cause: bucket.kind === 'unknown' ? '' : message[0].toUpperCase() + message.slice(1),
      count, lastSeen, times,
      fixed: bucket.dictation && workedSince,
      current: !(bucket.dictation && workedSince) && now - lastSeen < 86_400_000,
      dictation: bucket.dictation,
      action: section
        ? { type: 'settings', section, label: heardNothing ? 'Check the microphone' : fixLabelForKind(bucket.kind) ?? 'Open settings' }
        : brokenRun ? { type: 'run', id: brokenRun.id, label: 'Show the dictation' }
          : { type: 'logs', query: '', label: 'Show the logs' },
    });
  }

  const recent = runs.filter((run) => run.result === 'ok').slice(0, 5);
  const slowRuns = recent.filter((run) => run.slow);
  if (recent[0]?.slow && slowRuns.length >= 2) {
    const slow = recent[0].slow;
    const same = slowRuns.filter((run) => run.slow?.id === slow.id);
    problems.push({
      id: `slow:${slow.id}`, severity: 'warn', title: `${slow.label === 'Clean up' ? 'Cleanup' : slow.label === 'Transcribe' ? 'Transcription' : slow.label === 'Insert' ? 'Inserting text' : 'Preparing audio'} is slow`,
      error: `${formatDuration(slow.ms)} of ${formatDuration(recent[0].totalMs)}${slow.by ? `, ${slow.by}` : ''}`,
      cause: slow.id === 'transcribe' || slow.id === 'cleanup' ? 'The model or its provider is slow to answer. A faster model shortens every dictation.' : 'Something else on this computer may be holding it up.',
      count: same.length, lastSeen: recent[0].startedAt, times: same.map((run) => run.startedAt), current: true, fixed: false, dictation: true,
      action: slow.id === 'transcribe' || slow.id === 'cleanup' ? { type: 'settings', section: 'models', label: 'Choose a model' } : { type: 'run', id: recent[0].id, label: 'Show the dictation' },
    });
  }
  for (const finding of findings) {
    if (finding.severity !== 'warn' || finding.view !== 'resources') continue;
    problems.push({
      id: finding.id, severity: 'warn', title: finding.title, error: finding.metric, cause: finding.detail,
      count: 1, lastSeen: snapshot.generated_at_ms, times: [], current: true, fixed: false, dictation: false, action: { type: 'resources', label: 'Show resources' },
    });
  }

  const rank = (problem: Problem) => (problem.current ? 0 : 4) + (problem.severity === 'bad' ? 0 : 2) + (problem.dictation ? 0 : 1);
  return problems.sort((a, b) => rank(a) - rank(b) || b.lastSeen - a.lastSeen);
}

/** One sentence that answers "is something wrong?". */
export function verdictFor(snapshot: DiagnosticsSnapshot, runs: readonly Run[], problems: readonly Problem[]): Verdict {
  if (snapshot.generated_at_ms === 0) return { tone: 'waiting', title: 'Checking…', detail: '' };
  const current = problems.filter((problem) => problem.current);
  const finished = runs.filter((run) => run.result === 'ok' || run.result === 'partial' || run.result === 'failed');
  const typical = typicalRun(runs);
  const worked = finished.filter((run) => run.result === 'ok').length;
  const detail = finished.length
    ? `${worked} of the last ${finished.length} ${finished.length === 1 ? 'dictation' : 'dictations'} worked${typical ? `, usually in ${formatDuration(typical.total)}` : ''}.`
    : 'Dictate once to see how long each step takes.';
  if (finished[0]?.result === 'failed') {
    const streak = finished.findIndex((run) => run.result !== 'failed');
    const failed = streak < 0 ? finished.length : streak;
    return { tone: 'bad', title: failed > 1 ? `The last ${failed} dictations failed` : 'The last dictation failed', detail };
  }
  const bad = current.filter((problem) => problem.severity === 'bad');
  const things = (count: number) => (count === 1 ? '1 problem' : `${count} problems`);
  if (bad.some((problem) => problem.dictation)) return { tone: 'bad', title: `${things(bad.length)} with dictation`, detail };
  if (bad.length) return { tone: 'bad', title: finished.length ? `Dictation works, but there ${bad.length === 1 ? 'is' : 'are'} ${things(bad.length)}` : `${things(bad.length)} found`, detail };
  if (current.length === 1 && finished.length) return { tone: 'warn', title: `Dictation works, but ${lowerFirst(current[0].title)}`, detail };
  if (current.length) return { tone: 'warn', title: `Nothing is failing, but ${current.length === 1 ? 'one thing needs' : `${current.length} things need`} a look`, detail };
  return { tone: 'ok', title: finished.length ? 'Everything is working' : 'Nothing has failed', detail };
}

const lowerFirst = (text: string) => text[0].toLowerCase() + text.slice(1);

export interface DiagnosticsView { runs: Run[]; problems: Problem[]; notes: Finding[]; findings: Finding[]; verdict: Verdict }

export function readDiagnostics(snapshot: DiagnosticsSnapshot, frontend: readonly FrontendIpcMetric[], now = Date.now()): DiagnosticsView {
  const runs = buildRuns(snapshot);
  const findings = analyze(snapshot, frontend);
  const problems = buildProblems(snapshot, runs, findings, now);
  return { runs, problems, findings, verdict: verdictFor(snapshot, runs, problems), notes: findings.filter((finding) => finding.severity === 'info') };
}

/** Last pass before text leaves the app. The backend already redacts, this catches what slips through. */
export function scrubReport(text: string): string {
  return text
    .replace(/\b[\w.+-]+@[\w-]+(?:\.[\w-]+)+\b/g, '[email]')
    .replace(/verenu-sync:\/\/\S+/g, '[device]')
    .replace(/(?:file:\/\/)?(?:\/(?:home|Users|root|media|mnt|run\/user|var\/home|private|data\/user)\/?|[A-Za-z]:\\+Users\\+)[^\s"'`,;)\]]*/g, '[path]')
    .replace(/\b(?:Bearer\s+)\S+/gi, 'Bearer [key]')
    .replace(/\b(?:sk|gsk|xai|pk|rk|ghp|gho|github_pat)[-_][A-Za-z0-9_-]{8,}/g, '[key]')
    .replace(/\bAIza[A-Za-z0-9_-]{16,}/g, '[key]')
    .replace(/\b\d{1,3}(?:\.\d{1,3}){3}(?::\d+)?\b/g, '[address]')
    // Long unbroken tokens are keys or hashes. Trace ids keep their dashes and stay.
    .replace(/\b(?=[A-Za-z0-9]*\d)(?=[A-Za-z0-9]*[A-Za-z])[A-Za-z0-9]{32,}\b/g, '[key]')
    // Quoted sentences could be something a person said.
    .replace(/"[^"\n]{40,}"/g, '"[text]"');
}

/** One unit per column, so times line up and compare at a glance. */
export function shortDuration(ms: number | null | undefined): string {
  if (ms == null || !Number.isFinite(ms)) return '';
  if (ms < 60_000) return ms < 50 ? '<0.1 s' : `${(ms / 1_000).toFixed(1)} s`;
  return formatDuration(ms);
}
