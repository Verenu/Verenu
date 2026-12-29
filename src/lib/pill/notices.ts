/**
 * The few words for everything that can go wrong or needs a choice, and the
 * longer explanation the pill shows when someone points at it. Pure.
 */
import { classifyIpcError, severityForKind, type ErrorKind } from '../errors';
import { whyNoText } from './card';
import type { PillView } from './controller';
import type { GlyphName } from './glyphs';

export type Notice = {
  /** Fits on one line on every edge. */
  text: string;
  /** Empty if there is nothing to add. */
  detail: string;
  sign: Extract<GlyphName, 'bang' | 'micoff' | 'check' | 'flat' | 'broken'>;
  tone: 'ink' | 'danger' | 'warning';
  action: 'retry' | 'resume' | 'copy' | null;
};

const WORDS: Partial<Record<ErrorKind, string>> = {
  'already-recording': 'Already recording',
  'mic-permission': 'Mic access is blocked',
  'accessibility-permission': 'Can’t type into apps',
  'auth-401': 'API key not accepted',
  quota: 'Request limit reached',
  'too-short': 'Too short',
  'too-quiet': 'Too quiet to hear',
  'nothing-transcribed': 'Didn’t catch any words',
  'no-speech': 'Didn’t hear anything',
  'local-model-missing': 'Model not downloaded',
  'no-backend': 'No model chosen',
  'storage-full': 'Storage is full',
  'mic-unavailable': 'No microphone found',
  'mic-busy': 'Mic is busy',
  'audio-device': 'Couldn’t open the mic',
  'missing-key': 'API key is missing',
  'retry-expired': 'Recording is gone',
  'recording-interrupted': 'Recording was cut off',
  'recording-too-large': 'Recording is too long',
  'local-runtime': 'Cleanup couldn’t start',
  'model-download': 'Download didn’t work',
  'model-unavailable': 'Model not available',
  database: 'Couldn’t reach your data',
  'credential-store': 'Couldn’t read saved keys',
  clipboard: 'Clipboard is blocked',
  hotkey: 'Shortcut not available',
  'file-permission': 'File access is blocked',
  'file-missing': 'File is missing',
  timeout: 'Took too long',
  network: 'No connection',
  'provider-unavailable': 'Service isn’t answering',
  'provider-response': 'No usable answer',
};
const MIC_KINDS: ReadonlySet<ErrorKind> = new Set(['mic-permission', 'mic-unavailable', 'audio-device']);

type Known = [pattern: RegExp, text: string, detail?: string, look?: Partial<Pick<Notice, 'sign' | 'tone'>>];
const NO_AUDIO = /did not send any audio/i;
/** What the pipeline says in its own words. Without a detail, its sentence is the detail. */
const KNOWN: Known[] = [
  [NO_AUDIO, 'No mic input', 'Your microphone did not send any sound. Check it, then start a new dictation.', { sign: 'micoff' }],
  [/microphone input stopped/i, 'Mic stopped working', undefined, { sign: 'micoff' }],
  [/no internet connection/i, 'No connection', 'Check your network, then try again.', { tone: 'warning' }],
  [/audio fell behind/i, 'Recording was cut off'],
  [/no speech was found/i, 'Didn’t hear anything', 'There was no speech in this recording. Check your microphone, then start a new dictation.', { tone: 'warning' }],
  [/no text was left/i, 'No text left', 'Cleanup removed everything in this recording. Retry it, or choose a lighter cleanup.', { tone: 'warning' }],
  [/too old to retry/i, 'Recording is gone'],
  [/already running/i, 'Already dictating'],
  [/could not read its settings/i, 'Couldn’t read settings'],
  // The provider's answer, already put into a sentence by the backend.
  [/took too long to respond/i, 'Took too long', undefined, { tone: 'warning' }],
  [/could not connect to the provider/i, 'No connection', undefined, { tone: 'warning' }],
  [/temporarily unavailable/i, 'Service isn’t answering', undefined, { tone: 'warning' }],
  [/verenu could not read|did not return a usable/i, 'No usable answer', undefined, { tone: 'warning' }],
  [/rejected access/i, 'API key not accepted'],
  [/model or download was not found/i, 'Model not available', undefined, { tone: 'warning' }],
  [/recording this large/i, 'Recording is too long'],
  [/rejected the request/i, 'Request was refused', undefined, { tone: 'warning' }],
  [/failed to save transcription/i, 'Couldn’t save the text', 'The text could not be added to your history. Try again. If it keeps happening, restart Verenu.'],
  [/failed to prepare recording/i, 'Couldn’t read the recording', 'The recording could not be prepared for transcription. Try again, or start a new dictation.'],
  [/hold to talk/i, 'Hold to talk, or double-tap', 'Hold the shortcut while you speak, or double-tap it to go hands-free.', { sign: 'flat', tone: 'ink' }],
  [/inserted without cleanup/i, 'Pasted without cleanup', 'Your words and the clipboard text went in without being cleaned up.'],
  [/enter was not pressed/i, 'Pasted, not sent', 'Verenu could not see your text arrive in the same field, so it did not press Enter.', { tone: 'ink', sign: 'flat' }],
  [/no text to send/i, 'Nothing to send', 'You only said the send phrase.', { tone: 'ink', sign: 'flat' }],
  [/no text in clipboard/i, 'No text to paste', 'The clipboard had no text, so only your words went in.'],
  [/failed to copy/i, 'Couldn’t copy', 'Open Verenu and copy the text from your history.', { sign: 'bang', tone: 'warning' }],
  [/nothing to copy/i, 'Nothing to copy yet', '', { sign: 'flat' }],
  [/copied last dictation/i, 'Copied last dictation', ''],
  [/press ctrl\+v/i, 'Copied, press Ctrl+V', ''],
];

const UNKNOWN = 'Verenu could not complete this action. Try again. If it keeps happening, restart Verenu.';

const quotaOf = (raw: string) => {
  const service = raw.match(/\b(Groq|OpenAI|Google|Gemini|AssemblyAI|OpenRouter|xAI)\b/i)?.[0];
  return `${service ?? 'The service'} has reached its request limit.`;
};

function explain(raw: string): Pick<Notice, 'text' | 'detail' | 'sign' | 'tone'> {
  const { kind, message: full } = classifyIpcError(raw || UNKNOWN);
  const message = full.replace(/\bprovider\b/g, 'service');
  const tone = severityForKind(kind) === 'warning' ? 'warning' : 'danger';
  const known = KNOWN.find(([pattern]) => pattern.test(raw));
  if (known) {
    const [, text, detail = message, look] = known;
    return { text, detail, sign: 'bang', tone, ...look };
  }
  if (kind === 'quota') return { text: WORDS.quota!, detail: `${quotaOf(raw)} Wait a while, or choose another service in Settings.`, sign: 'bang', tone };
  const text = WORDS[kind] ?? (/^cleanup failed/i.test(raw) ? 'Cleanup didn’t work' : 'Something went wrong');
  return { text, detail: message, sign: MIC_KINDS.has(kind) ? 'micoff' : 'bang', tone };
}

/** What the pill has to say in this state, or null while everything is going well. */
export function noticeOf(view: Pick<PillView, 'state' | 'message' | 'copied' | 'steps'>): Notice | null {
  switch (view.state) {
    case 'error': {
      const why = whyNoText(view.steps);
      if (why) return { text: 'Couldn’t get the text', detail: `${why} Try again, or check your services in Settings.`, sign: 'bang', tone: 'warning', action: 'retry' };
      // Trying again cannot find words in a recording without any sound.
      return { ...explain(view.message), action: NO_AUDIO.test(view.message) ? null : 'retry' };
    }
    case 'clipboard_warning': {
      const notice = explain(view.message);
      return { ...notice, tone: notice.tone === 'ink' ? 'ink' : 'warning', action: null };
    }
    case 'copied':
      return { sign: 'check', tone: 'ink', ...known(view.message), action: null };
    case 'paste_failed': {
      if (view.copied) return { text: 'Copied', detail: '', sign: 'check', tone: 'ink', action: null };
      const partly = /partly/i.test(view.message);
      return {
        text: partly ? 'Partly pasted' : 'Not pasted',
        detail: partly
          ? 'Only some of the text went in. Copy all of it to paste it yourself.'
          : 'The text could not go into the app. Copy it to paste it yourself.',
        sign: 'bang', tone: 'warning', action: 'copy',
      };
    }
    case 'cancelled':
      return { text: 'Cancelled', detail: 'Your recording is still here. Undo to keep going.', sign: 'flat', tone: 'ink', action: 'resume' };
    case 'interrupted':
      return { text: 'Interrupted', detail: 'The recording stopped early. Undo to keep going.', sign: 'broken', tone: 'ink', action: 'resume' };
    default:
      return null;
  }
}

function known(raw: string) {
  const [, text, detail = '', look] = KNOWN.find(([pattern]) => pattern.test(raw)) ?? [null, raw, ''];
  return { text, detail, ...look };
}
