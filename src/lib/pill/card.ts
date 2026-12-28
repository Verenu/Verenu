/**
 * The words in the hover card: what is happening right now, and the steps that
 * led there. Every row is something the pipeline reported. Pure.
 */
import { isListening, isWorking, type PillView } from './controller';
import type { Step } from './steps';

const newest = <T>(list: T[]): T | undefined => list[list.length - 1];

export type Row = {
  /** The same row keeps its key while its words change. */
  key: string;
  text: string;
  /** Milliseconds, or the time it began if it is still going. */
  took?: number;
  since?: number;
  /** Too short to read most of the time, so it only shows if it is still there by then. */
  notBefore?: number;
  /** Counts in whole seconds, like a recording. */
  clock?: boolean;
  tone: 'ink' | 'muted' | 'danger' | 'warning';
};

/** What fits above the voice in the pill's window. */
export const MAX_ROWS = 7;

/** 0.9 s, 12 s, 1:04. */
export function formatTook(ms: number) {
  if (ms < 50) return '<0.1 s';
  if (ms < 9950) return `${(Math.max(0, ms) / 1000).toFixed(1)} s`;
  if (ms < 60_000) return `${Math.min(59, Math.round(ms / 1000))} s`;
  return formatClock(ms);
}
export function formatClock(ms: number) {
  const seconds = Math.floor(Math.max(0, ms) / 1000);
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
}
export function rowTime(row: Row, now: number) {
  const ms = row.since === undefined ? row.took : now - row.since;
  if (ms === undefined) return '';
  return row.clock ? formatClock(ms) : formatTook(ms);
}

export function cleanupLabel(level: string | null) {
  switch (level) {
    case null: return '';
    case 'none': return 'No cleanup';
    case 'rules': return 'Basic cleanup';
    default: return `${level[0].toUpperCase()}${level.slice(1)} cleanup`;
  }
}

const isAttempt = (step: Step) => step.kind === 'transcribe' || step.kind === 'clean';
const who = (step: Step) => step.service ?? (step.local ? 'The local model' : 'The service');

/** Whether an attempt follows one that failed, and at the same service. */
function follows(steps: Step[], step: Step): 'retry' | 'backup' | null {
  const before = newest(steps.slice(0, steps.indexOf(step)).filter((other) =>
    other.kind === step.kind && (other.state === 'failed' || other.state === 'skipped')));
  if (!before) return null;
  return before.service === step.service && before.local === step.local ? 'retry' : 'backup';
}

function whatFailed(step: Step) {
  const name = who(step);
  switch (step.reason) {
    case 'timeout': return `${name} took too long`;
    case 'network': return `${name} could not be reached`;
    case 'provider_unavailable': return `${name} is having problems`;
    case 'auth_failed': return `${name} did not accept the key`;
    case 'rate_limited': return `${name} is over its limit`;
    case 'request_rejected': return `${name} refused the request`;
    case 'model_not_downloaded': return 'The local model is not downloaded';
    case 'empty_response': return step.kind === 'transcribe' ? `${name} heard no words` : `${name} sent nothing back`;
    case 'output_rejected': return `${name} gave an unusable answer`;
    default: return `${name} failed`;
  }
}

/** A local model loads for the step that was already waiting for it. */
function loadedFor(steps: Step[], step: Step) {
  const asked = newest(steps.slice(0, steps.indexOf(step)).filter(isAttempt));
  return asked?.kind === 'clean' ? 'cleanup' : 'speech';
}

/** Who failed and why, when more than one service was asked for the text and none gave it. */
export function whyNoText(steps: Step[]): string {
  const asked = steps.filter((step) => step.kind === 'transcribe');
  if (asked.some((step) => step.state === 'done')) return '';
  const last = new Map(asked.filter((step) => step.state === 'failed').map((step) => [step.service ?? 'local', step]));
  return last.size > 1 ? `${[...last.values()].map(whatFailed).join('. ')}.` : '';
}

export function sentence(steps: Step[], step: Step, app = false): string {
  const { kind, state, service } = step;
  if (state === 'failed') return kind === 'paste' ? 'Could not paste' : whatFailed(step);
  if (state === 'skipped') return `Skipped ${service ?? 'the local model'}, no connection`;
  if (state === 'dropped') return `${who(step)} was not needed`;
  const done = state === 'done';
  const again = done ? null : follows(steps, step);
  switch (kind) {
    case 'record': return 'Recorded';
    case 'check': return done ? 'Checked for speech' : 'Checking for speech';
    case 'load': return `${done ? 'Loaded' : 'Loading'} the ${loadedFor(steps, step)} model`;
    case 'transcribe':
      if (step.local) return done ? 'Transcribed on this computer' : 'Transcribing on this computer';
      if (done) return `Text from ${service ?? 'the service'}`;
      return again === 'retry' ? `Asked ${service} again, waiting for text`
        : again ? `Sent to ${service} instead` : `Sent to ${service ?? 'the service'}, waiting for text`;
    case 'clean':
      if (step.reason === 'cached') return 'Reused an earlier cleanup';
      if (step.local) return done ? 'Cleaned up on this computer' : 'Cleaning up on this computer';
      if (done) return `Cleaned up with ${service ?? 'the service'}`;
      return again === 'retry' ? `Asking ${service} again`
        : again ? `Cleaning up with ${service} instead` : `Cleaning up with ${service ?? 'the service'}`;
    case 'paste':
      if (app) return `${done ? 'Sent' : 'Sending'} to ${service ?? 'the app'}`;
      return `${done ? 'Pasted' : 'Pasting'} into ${service ?? 'the app'}`;
  }
}

const row = (steps: Step[], step: Step, app: boolean): Row => ({
  key: `step${step.id}`,
  text: sentence(steps, step, app),
  ...(step.state === 'running' ? { since: step.startedAt }
    : step.state === 'skipped' || step.reason === 'cached' ? {} : { took: step.took ?? 0 }),
  tone: step.state === 'failed' ? 'warning' : step.state === 'running' ? 'ink' : 'muted',
});

const endOf = (step: Step) => step.startedAt + (step.took ?? 0);

/** How long the user has waited since they stopped talking. */
function waited(steps: Step[]) {
  const work = steps.filter((step) => step.kind !== 'record');
  if (!work.length) return 0;
  const recorded = steps.find((step) => step.kind === 'record');
  return Math.max(...work.map(endOf)) - (recorded ? endOf(recorded) : work[0].startedAt);
}

const NAMES = { load: 'Model', transcribe: 'Text', clean: 'Cleanup' } as const;

/** Finished work in one short line, with failed tries counted in. */
function soFar(steps: Step[], current: Step | undefined) {
  const parts = (['load', 'transcribe', 'clean'] as const).flatMap((kind) => {
    if (kind === current?.kind && current.state === 'running') return [];
    const own = steps.filter((step) => step.kind === kind && step.took && step.state !== 'dropped');
    return own.length ? [`${NAMES[kind]} ${formatTook(own.reduce((sum, step) => sum + step.took!, 0))}`] : [];
  });
  if (parts.length) return parts.join(' · ');
  const recorded = steps.find((step) => step.kind === 'record');
  return recorded ? `Recorded ${formatTook(recorded.took ?? 0)}` : '';
}

const TROUBLE = {
  muted: ['No mic input', 'No sound from the microphone', 'danger'],
  unheard: ['Can’t hear you', 'Check that the right mic is on', 'warning'],
  weak: ['Too quiet', 'Move closer or turn the mic up', 'warning'],
} as const;
export type Trouble = keyof typeof TROUBLE;

/** What is wrong with the microphone, once it has been wrong long enough to say so. */
export function troubleOf(view: Readonly<PillView>): Trouble | null {
  if (!isListening(view.state) || view.demo) return null;
  if (view.audio === 'muted') return 'muted';
  return view.trouble && (view.audio === 'unheard' || view.audio === 'weak') ? view.audio : null;
}
export const troubleText = (trouble: Trouble | null) => trouble ? TROUBLE[trouble][0] : '';

/** Rows for the open card, or none if there is nothing to add. `all` lists every step. */
export function cardRows(view: Readonly<PillView>, all: boolean): { rows: Row[]; more: boolean } {
  if (isListening(view.state)) {
    const trouble = troubleOf(view);
    const [head, help, tone] = trouble ? TROUBLE[trouble] : ['Listening', '', 'ink'] as const;
    const sub = help || [view.context, cleanupLabel(view.cleanup)].filter(Boolean).join(' · ');
    return {
      rows: [
        { key: 'listening', text: head, since: view.listeningSince, clock: true, tone },
        ...(sub ? [{ key: 'sub', text: sub, tone: 'muted' } as const] : []),
      ],
      more: false,
    };
  }
  const { steps } = view;
  if (!(isWorking(view.state) || (view.state === 'done' && steps.length))) return { rows: [], more: false };
  if (all && steps.length) {
    const rows = steps.map((step) => row(steps, step, view.app));
    if (view.state === 'done') rows.push({ key: 'total', text: 'Waited in total', took: waited(steps), tone: 'ink' });
    const extra = rows.length - MAX_ROWS;
    if (extra > 0) rows.splice(0, extra + 1, { key: 'earlier', text: `${extra + 1} earlier steps`, tone: 'muted' });
    return { rows, more: true };
  }
  const sub = (text: string): Row => ({ key: 'sub', text, tone: 'muted' });
  // Getting the recording ready takes a moment. The card waits for real news instead of folding up.
  if (steps.every((step) => step.kind === 'record' || step.kind === 'check')) {
    const checking = steps.some((step) => step.kind === 'check');
    const since = view.workingSince;
    return {
      rows: [
        { key: 'ready', text: checking ? 'Checking for speech' : 'Preparing the recording', since, notBefore: since + 400, tone: 'ink' },
        sub(soFar(steps, undefined)),
      ],
      more: steps.length > 0,
    };
  }
  // Two services can be asked at once. The one that is still going is the news.
  const running = steps.filter((step) => step.state === 'running');
  const current = newest(running) ?? newest(steps)!;
  const head = row(steps, current, view.app);
  if (running.length > 1 && running.every((step) => step.kind === 'transcribe')) {
    head.text = `Sent to ${running.map((step) => step.service ?? 'this computer').join(' and ')}`;
    head.since = Math.min(...running.map((step) => step.startedAt));
  }
  if (current.state === 'done') head.tone = 'ink';
  const failed = follows(steps, current) && newest(steps.filter((step) => step.kind === current.kind && step.state === 'failed'));
  return {
    rows: [head, sub(current.state === 'running' && failed ? whatFailed(failed) : soFar(steps, current))],
    more: true,
  };
}
