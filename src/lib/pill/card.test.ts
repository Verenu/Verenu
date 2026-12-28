import { describe, expect, it } from 'vitest';
import { MAX_ROWS, cardRows, formatTook, rowTime, sentence, troubleOf } from './card';
import type { PillView } from './controller';
import { readSteps, type Step } from './steps';

let id = 0;
const step = (over: Partial<Step>): Step => ({
  id: ++id, kind: 'transcribe', service: null, local: false, state: 'done', reason: null, startedAt: 0, took: 100, ...over,
});
const running = { state: 'running', took: null } as const;
const view = (over: Partial<PillView>): PillView => ({
  state: 'transcribing', edge: 'bottom', context: null, app: false, cleanup: null, message: '', audio: 'healthy',
  trouble: false, copied: false, demo: false, monitorScale: 1, loading: 'speech', loadMs: 0, steps: [],
  listeningSince: 0, workingSince: 0, open: true, all: false, ...over,
});
const texts = (over: Partial<PillView>, all = false) => cardRows(view(over), all).rows.map((row) => row.text);

describe('while listening', () => {
  it('says so, with the context and cleanup under it', () => {
    expect(texts({ state: 'handsfree', context: 'Everywhere', cleanup: 'medium' })).toEqual(['Listening', 'Everywhere · Medium cleanup']);
    expect(texts({ state: 'recording' })).toEqual(['Listening']);
  });
  it('puts the full text of a microphone problem in the card', () => {
    expect(texts({ state: 'handsfree', audio: 'muted' })[0]).toBe('No mic input');
    expect(texts({ state: 'handsfree', audio: 'unheard', trouble: true })[0]).toBe('Can’t hear you');
    expect(texts({ state: 'handsfree', audio: 'weak', trouble: true })[0]).toBe('Too quiet');
  });
  it('gives a quiet speaker time before calling it a problem', () => {
    expect(troubleOf(view({ state: 'recording', audio: 'unheard' }))).toBeNull();
    expect(troubleOf(view({ state: 'transcribing', audio: 'muted' }))).toBeNull();
  });
});

describe('while working', () => {
  const recorded = step({ kind: 'record', took: 3400 });

  it('follows the whole way in plain words', () => {
    const asked = step({ service: 'Groq', ...running });
    expect(texts({ steps: [recorded, asked] })).toEqual(['Sent to Groq, waiting for text', 'Recorded 3.4 s']);
    const text = step({ service: 'Groq', took: 700 });
    const clean = step({ kind: 'clean', service: 'Gemini', ...running });
    expect(texts({ steps: [recorded, text, clean] })).toEqual(['Cleaning up with Gemini', 'Text 0.7 s']);
    const cleaned = { ...clean, state: 'done', took: 900 } as Step;
    const paste = step({ kind: 'paste', service: 'T3 Code', ...running });
    expect(texts({ steps: [recorded, text, cleaned, paste] })).toEqual(['Pasting into T3 Code', 'Text 0.7 s · Cleanup 0.9 s']);
  });
  it('waits for real news instead of folding up', () => {
    const since = 2_400_000;
    // Nothing has been reported yet, or only the recording: the time counts from when it stopped.
    for (const steps of [[], [{ ...recorded, startedAt: since - 45_000, took: 45_000 }]]) {
      const { rows } = cardRows(view({ workingSince: since, steps }), false);
      expect(rows).toHaveLength(2);
      expect(rows[0]).toMatchObject({ text: 'Preparing the recording', notBefore: since + 400 });
      expect(rowTime(rows[0], since + 1200)).toBe('1.2 s');
    }
    expect(texts({ steps: [recorded, step({ kind: 'check', ...running })] })[0]).toBe('Checking for speech');
  });
  it('explains a retry and a backup', () => {
    const failed = step({ service: 'Groq', state: 'failed', reason: 'provider_unavailable' });
    expect(texts({ steps: [failed, step({ service: 'Gemini', ...running })] }))
      .toEqual(['Sent to Gemini instead', 'Groq is having problems']);
    expect(texts({ steps: [failed, step({ service: 'Groq', ...running })] })[0]).toBe('Asked Groq again, waiting for text');
  });
  it('names both services that are asked at once', () => {
    expect(texts({ steps: [step({ service: 'Groq', ...running }), step({ service: 'Gemini', ...running })] })[0])
      .toBe('Sent to Groq and Gemini');
  });
  it('says what runs on this computer', () => {
    expect(texts({ steps: [step({ local: true, ...running })] })[0]).toBe('Transcribing on this computer');
    const asked = step({ local: true });
    const load = step({ kind: 'load', ...running });
    expect(sentence([asked, load], load)).toBe('Loading the speech model');
  });
  it('has a sentence for every reason, and never shows a raw code', () => {
    for (const reason of ['timeout', 'network', 'auth_failed', 'rate_limited', 'request_rejected', 'empty_response', 'something_new']) {
      const failed = step({ service: 'Groq', state: 'failed', reason });
      expect(sentence([failed], failed)).toMatch(/^Groq /);
      expect(sentence([failed], failed)).not.toContain('_');
    }
  });
});

describe('the full list', () => {
  it('has every step in order and the whole wait at the end', () => {
    const steps = [
      step({ kind: 'record', startedAt: 0, took: 2000 }),
      step({ service: 'Groq', state: 'failed', reason: 'timeout', startedAt: 2000, took: 1000 }),
      step({ service: 'Gemini', startedAt: 3000, took: 500 }),
      step({ kind: 'paste', service: 'Foot', startedAt: 3500, took: 100 }),
    ];
    const { rows } = cardRows(view({ state: 'done', steps }), true);
    expect(rows.map((row) => row.text)).toEqual([
      'Recorded', 'Groq took too long', 'Text from Gemini', 'Pasted into Foot', 'Waited in total',
    ]);
    expect(rows[4].took).toBe(1600);
    // The short card gives the paste its own time too.
    expect(cardRows(view({ state: 'done', steps }), false).rows[0]).toMatchObject({ text: 'Pasted into Foot', took: 100 });
  });
  it('counts the whole wait from the end of the recording, not from the first step', () => {
    const steps = [
      step({ kind: 'record', startedAt: 0, took: 2000 }),
      step({ kind: 'check', startedAt: 5000, took: 100 }),
      step({ service: 'Groq', startedAt: 5100, took: 900 }),
    ];
    expect(cardRows(view({ state: 'done', steps }), true).rows.slice(-1)[0]).toMatchObject({ text: 'Waited in total', took: 4000 });
  });
  it('folds the oldest steps when they do not fit', () => {
    const steps = Array.from({ length: 12 }, () => step({ service: 'Groq' }));
    const { rows } = cardRows(view({ steps }), true);
    expect(rows).toHaveLength(MAX_ROWS);
    expect(rows[0].text).toBe('6 earlier steps');
  });
});

it('has nothing to add to a done pill without steps, or to an error', () => {
  expect(texts({ state: 'done' })).toEqual([]);
  expect(texts({ state: 'error' })).toEqual([]);
});

it('writes times people can read', () => {
  expect([20, 700, 9940, 9960, 59_400, 59_600, 64_000].map(formatTook)).toEqual(['<0.1 s', '0.7 s', '9.9 s', '10 s', '59 s', '59 s', '1:04']);
  expect(rowTime({ key: 'a', text: '', since: 1000, clock: true, tone: 'ink' }, 8500)).toBe('0:07');
  expect(rowTime({ key: 'a', text: '', tone: 'ink' }, 0)).toBe('');
});

it('reads steps from the backend and drops what it cannot read', () => {
  const good = { id: 1, kind: 'clean', service: ' Gemini ', local: false, state: 'done', reason: null, age: 300, took: 200 };
  expect(readSteps([good, null, 'x', { id: 2 }], 1000)).toEqual([
    { id: 1, kind: 'clean', service: 'Gemini', local: false, state: 'done', reason: null, startedAt: 700, took: 200 },
  ]);
  expect(readSteps(undefined, 0)).toEqual([]);
});
