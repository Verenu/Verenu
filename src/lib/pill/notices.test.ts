import { describe, expect, it } from 'vitest';
import { noticeOf, type Notice } from './notices';
import type { PillView } from './controller';
import type { Step } from './steps';

const say = (state: PillView['state'], message = '', copied = false, steps: Step[] = []) => noticeOf({ state, message, copied, steps })!;

/** Sentences the backend really sends, with the words the pill should show. */
const ERRORS: [raw: string, text: string][] = [
  ['No speech detected', 'Didn’t hear anything'],
  ['Audio too quiet — check your mic', 'Too quiet to hear'],
  ['Recording too short', 'Too short'],
  ['Nothing transcribed - please try speaking more clearly', 'Didn’t catch any words'],
  ['Your microphone did not send any audio. Check it, then try again.', 'No mic input'],
  ['Microphone input stopped unexpectedly. Check that your microphone is connected, then try again.', 'Mic stopped working'],
  ['Recording was interrupted because audio fell behind and samples were dropped. Please try again.', 'Recording was cut off'],
  ['No internet connection — check your network and try again.', 'No connection'],
  ['AUTH_401 provider=Groq category=invalid_or_revoked_key', 'API key not accepted'],
  ['HTTP 429 too many requests', 'Request limit reached'],
  ['HTTP 503 service unavailable', 'Service isn’t answering'],
  ['HTTP 413 too large', 'Recording is too long'],
  ['request timed out', 'Took too long'],
  ['No API key saved for Groq', 'API key is missing'],
  ['Download the selected local model first', 'Model not downloaded'],
  ['Failed to save transcription: disk I/O', 'Couldn’t save the text'],
  ['Failed to prepare recording audio', 'Couldn’t read the recording'],
  ['Cleanup failed: something odd', 'Cleanup didn’t work'],
  ['No speech was found in this recording', 'Didn’t hear anything'],
  ['No text was left after cleanup', 'No text left'],
  ['This recording is too old to retry. Dictate it again.', 'Recording is gone'],
  ['A dictation is already running in this session', 'Already dictating'],
  ['Verenu could not read its settings. Try again.', 'Couldn’t read settings'],
  ['No configured transcription backend is available', 'No model chosen'],
  ['Download the selected local model.', 'Model not downloaded'],
  ['The provider took too long to respond. Check your connection, then try again or choose another provider.', 'Took too long'],
  ['Cleanup failed: The provider is temporarily unavailable. Wait a moment, then try again or choose another provider.', 'Service isn’t answering'],
  ['Verenu could not connect to the provider. Check your internet connection and any VPN or firewall, then try again.', 'No connection'],
  ['The provider returned a response Verenu could not read. Try again or choose another model in Settings > Models & providers.', 'No usable answer'],
  ['The provider did not return a usable result. Try again or choose another model in Settings > Models & providers.', 'No usable answer'],
  ['The provider rejected access. Check your API key and account access in Settings > Models & providers.', 'API key not accepted'],
  ['The requested model or download was not found. Refresh the model list in Settings > Models & providers and choose an available model.', 'Model not available'],
  ['The provider could not accept a recording this large. Try a shorter dictation or choose another transcription provider.', 'Recording is too long'],
  ["The provider's request limit was reached. Wait for it to reset, check your provider plan, or choose another provider.", 'Request limit reached'],
  ['Groq request limit reached. Wait for it to reset, check your provider plan, or choose another provider.', 'Request limit reached'],
  ['The provider rejected the request (HTTP 400). Check the selected model and language in Settings > Models & providers, then try again.', 'Request was refused'],
  ['something nobody planned for', 'Something went wrong'],
  ['', 'Something went wrong'],
];

const tidy = (notice: Notice) => {
  expect(notice.text.length, notice.text).toBeLessThanOrEqual(28);
  expect(notice.text).not.toMatch(/[.—\n]/);
  expect(notice.text).not.toBe('');
};

describe('errors', () => {
  it.each(ERRORS)('%s', (raw, text) => {
    const notice = say('error', raw);
    expect(notice).toMatchObject({ text, action: text === 'No mic input' ? null : 'retry' });
    tidy(notice);
    // The explanation is a real sentence, not the few words again.
    expect(notice.detail.length).toBeGreaterThan(notice.text.length);
  });

  it('reads nothing heard as a warning and a broken microphone as an error', () => {
    expect(say('error', 'No speech detected').tone).toBe('warning');
    expect(say('error', 'No microphone detected')).toMatchObject({ tone: 'danger', sign: 'micoff' });
  });

  it('offers no retry to another app, which has no recording to try again', () => {
    expect(say('clipboard_warning', 'No speech detected')).toMatchObject({ text: 'Didn’t hear anything', action: null });
  });
});

it('keeps the action each problem needs', () => {
  expect(say('paste_failed', 'Not pasted')).toMatchObject({ text: 'Not pasted', action: 'copy' });
  expect(say('paste_failed', 'Partly pasted')).toMatchObject({ text: 'Partly pasted', action: 'copy' });
  expect(say('paste_failed', 'Not pasted', true)).toMatchObject({ text: 'Copied', action: null, sign: 'check' });
  expect(say('cancelled').action).toBe('resume');
  expect(say('interrupted').action).toBe('resume');
});

it('keeps notices short', () => {
  for (const raw of [
    'Hold to talk, or double-tap for hands-free', 'Clipboard inserted without cleanup', 'No text in clipboard',
  ]) tidy(say('clipboard_warning', raw));
  for (const raw of [
    'Copied last dictation to clipboard', 'Failed to copy last dictation', 'Nothing to copy yet', 'Text copied — press Ctrl+V to paste',
  ]) tidy(say('copied', raw));
  // A failure never gets the check.
  expect(say('copied', 'Failed to copy last dictation').sign).toBe('bang');
});

it('has nothing to say while all is well', () => {
  for (const state of ['idle', 'recording', 'handsfree', 'transcribing', 'done'] as const) {
    expect(noticeOf({ state, message: '', copied: false, steps: [] })).toBeNull();
  }
});

it('names every service that failed, but only when more than one did', () => {
  const failed = (service: string, reason: string, state: Step['state'] = 'failed'): Step =>
    ({ id: 1, kind: 'transcribe', service, local: false, state, reason, startedAt: 0, took: 1 });
  const both = say('error', 'Request limit reached', false, [failed('Groq', 'auth_failed'), failed('Gemini', 'rate_limited')]);
  expect(both.text).toBe('Couldn’t get the text');
  expect(both.detail).toContain('Groq did not accept the key. Gemini is over its limit.');
  expect(say('error', 'Request limit reached', false, [failed('Groq', 'rate_limited')]).text).toBe('Request limit reached');
  expect(say('error', 'No speech detected', false, [failed('Groq', 'timeout'), failed('Gemini', 'x', 'done')]).text).toBe('Didn’t hear anything');
});

it('explains a limit in whole sentences', () => {
  expect(say('error', 'Request limit reached').detail).toBe('The service has reached its request limit. Wait a while, or choose another service in Settings.');
  expect(say('error', 'Groq request limit reached').detail).toMatch(/^Groq has reached/);
});
