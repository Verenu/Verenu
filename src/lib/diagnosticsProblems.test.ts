import { describe, expect, it } from 'vitest';
import type { DiagnosticsSnapshot, FailureEvent, FailureGroup, PipelineTrace, SpanRecord } from './diagnostics';
import { buildRuns, plainError, readDiagnostics, scrubReport } from './diagnosticsProblems';

const NOW = 1_000_000_000;

function snapshot(over: Partial<DiagnosticsSnapshot> = {}): DiagnosticsSnapshot {
  return {
    generated_at_ms: NOW, profiler_enabled: true, profiling_recording: false, current_resource: null,
    resource_samples: [], latest_failures: [], failure_groups: [], active_pipelines: [], recent_pipelines: [],
    logs: [], operations: [], runtime: {}, health: { dropped_logs: 0, dropped_failures: 0, dropped_traces: 0 } as DiagnosticsSnapshot['health'], ...over,
  };
}

function run(id: string, agoMs: number, stages: Record<string, number>, over: Partial<PipelineTrace> = {}, lastOutcome = 'success'): PipelineTrace {
  let at = NOW - agoMs;
  const start = at;
  const names = Object.keys(stages);
  const spans = names.map((stage, index): SpanRecord => {
    const span = { span_id: `${id}-${stage}`, trace_id: id, operation: stage, stage, started_at_ms: at, ended_at_ms: at + stages[stage], duration_ms: stages[stage], outcome: index === names.length - 1 ? lastOutcome : 'success' };
    at += stages[stage];
    return span;
  });
  return { trace_id: id, root_operation: 'dictation', started_at_ms: start, ended_at_ms: at, duration_ms: at - start, outcome: 'success', spans, ...over };
}

const good = (id: string, agoMs: number) => run(id, agoMs, { capture: 100, transcription: 600, cleanup: 500, injection: 50 });
const failed = (id: string, agoMs: number, stages: Record<string, number> = { capture: 100, transcription: 900 }) => run(id, agoMs, stages, { outcome: 'failure' }, 'cancelled');
const event = (agoMs: number, cause: string, over: Partial<FailureEvent> = {}): FailureEvent => ({ id: `${agoMs}${cause}`, timestamp_ms: NOW - agoMs, subsystem: 'verenu::pipeline', cause, fingerprint: cause.slice(0, 8), ...over });
const group = (agoMs: number, count: number, cause: string): FailureGroup => ({ fingerprint: cause.slice(0, 8), count, first_seen_ms: 0, last_seen_ms: NOW - agoMs, subsystem: 'verenu::pipeline', representative_cause: cause });
const read = (snap: DiagnosticsSnapshot) => readDiagnostics(snap, [], NOW);

describe('runs', () => {
  it('puts the error on the stage that failed and marks later stages as not reached', () => {
    const [view] = buildRuns(snapshot({
      recent_pipelines: [failed('a', 5_000)],
      latest_failures: [event(3_900, 'pipeline: transcription failed gen=4 error=HTTP 503 from Groq')],
    }));
    expect(view).toMatchObject({ result: 'failed', resultLabel: 'Failed', error: 'HTTP 503 from Groq', kind: 'provider-unavailable' });
    expect(view.stages.map((stage) => stage.state)).toEqual(['ok', 'failed', 'not-reached', 'not-reached']);
  });

  it('does not call a cancelled or silent dictation a failure', () => {
    const runs = buildRuns(snapshot({
      recent_pipelines: [failed('cancelled', 50_000), failed('silent', 20_000)],
      latest_failures: [event(18_900, 'pipeline error: No speech detected')],
      logs: [{ timestamp_ms: NOW - 49_000, level: 'info', subsystem: 'verenu::pipeline', message: 'pipeline: cancelled gen=3' }],
    }));
    expect(runs.map((item) => item.resultLabel)).toEqual(['No speech', 'Cancelled']);
    expect(read(snapshot({ recent_pipelines: [failed('cancelled', 50_000)] })).verdict.tone).toBe('ok');
  });

  it('says which stages are still to come', () => {
    const live = run('live', 500, { capture: 200, transcription: 300 }, { ended_at_ms: null, duration_ms: null, outcome: 'running' });
    live.spans[1] = { ...live.spans[1], ended_at_ms: null, duration_ms: null, outcome: 'running' };
    const [view] = buildRuns(snapshot({ active_pipelines: [live] }));
    expect(view.result).toBe('running');
    expect(view.stages.map((stage) => stage.state)).toEqual(['ok', 'running', 'waiting', 'waiting']);
  });

  it('shows a dictation that finished but was not inserted', () => {
    const [view] = buildRuns(snapshot({ recent_pipelines: [good('a', 5_000)], latest_failures: [event(3_700, 'inject: Wayland clipboard unavailable')] }));
    expect(view).toMatchObject({ result: 'partial', resultLabel: 'Not inserted' });
    expect(view.stages[3].state).toBe('failed');
  });

  it('calls a stage slow only against the usual time or a long wait', () => {
    const slow = run('slow', 1_000, { capture: 100, transcription: 1_700, cleanup: 500, injection: 50 });
    const runs = buildRuns(snapshot({ recent_pipelines: [good('a', 50_000), good('b', 40_000), good('c', 30_000), good('d', 20_000), slow] }));
    expect(runs[0].slow?.id).toBe('transcribe');
    expect(runs[1].slow).toBeNull();
    expect(buildRuns(snapshot({ recent_pipelines: [slow] }))[0].slow).toBeNull();
  });
});

describe('problems and verdict', () => {
  it('counts one failed dictation once, though two layers log it', () => {
    const view = read(snapshot({
      recent_pipelines: [good('ok', 60_000), failed('a', 30_000), failed('b', 5_000)],
      latest_failures: [
        event(28_900, 'pipeline: transcription failed gen=1 error=HTTP 429 from groq'), event(28_880, 'pipeline error: Something went wrong here.'),
        event(3_900, 'pipeline: transcription failed gen=2 error=HTTP 429 from groq'), event(3_880, 'pipeline error: Something went wrong here.'),
      ],
      failure_groups: [group(3_900, 2, 'pipeline: transcription failed gen=2 error=HTTP 429 from groq'), group(3_880, 2, 'pipeline error: Something went wrong here.')],
    }));
    expect(view.problems).toHaveLength(1);
    expect(view.problems[0]).toMatchObject({ title: 'Groq has reached its request limit', count: 2, error: 'HTTP 429 from groq', current: true, action: { type: 'settings', section: 'keys' } });
    expect(view.verdict).toMatchObject({ tone: 'bad', title: 'The last 2 dictations failed' });
  });

  it('moves a failure to earlier once dictation works again', () => {
    const view = read(snapshot({
      recent_pipelines: [failed('a', 30_000), good('b', 5_000)],
      latest_failures: [event(28_900, 'pipeline: transcription failed gen=1 error=request timed out')],
    }));
    expect(view.problems[0]).toMatchObject({ current: false, fixed: true });
    expect(view.verdict).toMatchObject({ tone: 'ok', title: 'Everything is working' });
  });

  it('does not call an old failure fixed when nothing has worked since', () => {
    const view = read(snapshot({ latest_failures: [event(90_000_000, 'pipeline: transcription failed gen=1 error=request timed out')] }));
    expect(view.problems[0]).toMatchObject({ current: false, fixed: false });
  });

  it('separates a failure elsewhere from dictation', () => {
    const view = read(snapshot({ recent_pipelines: [good('b', 5_000)], latest_failures: [event(9_000, 'no reachable address for peer', { subsystem: 'verenu::sync' })] }));
    expect(view.verdict.title).toBe('Dictation works, but there is 1 problem');
    expect(view.problems[0].action).toMatchObject({ type: 'settings', section: 'sync' });
  });

  it('keeps an unknown error readable and points at the dictation', () => {
    const view = read(snapshot({ recent_pipelines: [failed('a', 5_000)], latest_failures: [event(3_900, 'pipeline: transcription failed gen=9 error=decoder returned code 7')] }));
    expect(view.problems[0]).toMatchObject({ title: 'Transcription fails', error: 'decoder returned code 7', cause: '', action: { type: 'run', id: 'a' } });
  });

  it('mentions silence only after it keeps happening', () => {
    const silent = (count: number) => read(snapshot({ latest_failures: Array.from({ length: count }, (_, i) => event(10_000 * (i + 1), 'pipeline error: No speech detected')) })).problems;
    expect(silent(2)).toEqual([]);
    expect(silent(3)[0]).toMatchObject({ severity: 'warn', title: 'The microphone picks up no speech' });
  });
});

describe('text for sharing', () => {
  it('unwraps the pipeline prefix', () => {
    expect(plainError('pipeline: transcription failed gen=12 error=HTTP 500')).toBe('HTTP 500');
    expect(plainError('pipeline error: Nothing worked.')).toBe('Nothing worked.');
  });

  it('removes paths, people, addresses, keys, and quoted sentences', () => {
    const clean = scrubReport([
      'open path=/home/someone/.config/verenu/settings.json failed', "read 'C:\\Users\\Someone\\file.wav'", 'mail person@example.com',
      'peer 192.168.1.20:48211', 'key gsk_abcdefghijklmnop1234 and AIzaSyA1234567890abcdefgh', 'token 0123456789abcdef0123456789abcdef',
      'text "this is a long sentence that somebody could have dictated"', 'trace 123e4567-e89b-12d3-a456-426614174000',
    ].join('\n'));
    expect(clean).not.toMatch(/someone|example\.com|192\.168|gsk_a|AIzaSy|0123456789abcdef|dictated/i);
    expect(clean).toContain('trace 123e4567-e89b-12d3-a456-426614174000');
    expect(clean).toContain('open path=[path] failed');
  });
});
