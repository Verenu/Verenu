export type DictationState = 'recording' | 'processing' | 'done' | 'failed' | 'cancelled';

export type VerenuErrorCode =
  // Connection
  | 'not_running' | 'unauthorized' | 'permission_required' | 'denied' | 'rate_limited'
  // Starting
  | 'busy' | 'not_ready'
  // Failed
  | 'too_short' | 'too_quiet' | 'no_speech' | 'transcription_failed' | 'capture_failed' | 'internal'
  // Cancelled
  | 'cancelled_by_app' | 'cancelled_by_user' | 'client_gone' | 'revoked'
  | (string & {});

export class VerenuError extends Error {
  readonly code: VerenuErrorCode;
  /** Set with `not_ready`. */
  readonly reason?: NotReadyReason;
}

export type NotReadyReason = 'not_configured' | 'consent_required' | 'mic_unavailable' | (string & {});

export interface VerenuOptions {
  /** Shown to the user when they approve your app and while it records. 1 to 40 characters. */
  name: string;
  /** Where to keep the access token. Created with owner-only permissions. */
  tokenFile: string;
  /** Verenu's data folder. Only needed for a non-standard install or tests. */
  dataDir?: string;
}

export interface Dictation {
  /** Resolves with the final text. Rejects with a VerenuError if the dictation fails or is cancelled. */
  readonly text: Promise<string>;
  /** Stops recording and resolves with the final text. */
  stop(): Promise<string>;
  /** Throws the recording away. */
  cancel(): Promise<void>;
}

export class Verenu {
  constructor(options: VerenuOptions);
  isRunning(): Promise<boolean>;
  isConnected(): Promise<boolean>;
  connect(options?: {
    /** Show this code. The user compares it with the one in Verenu. */
    onCode?: (code: string) => void;
    signal?: AbortSignal;
  }): Promise<void>;
  disconnect(): Promise<void>;
  ready(): Promise<{ ready: boolean; busy: boolean; reason?: NotReadyReason }>;
  start(options?: {
    onState?: (state: DictationState) => void;
    /** Microphone level from 0 to 1, about ten times a second while recording. */
    onLevel?: (level: number) => void;
    /** Aborting cancels the dictation. */
    signal?: AbortSignal;
  }): Promise<Dictation>;
}
