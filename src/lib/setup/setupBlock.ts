import type { TryItReadiness } from './tryItReadiness';

export type CorePermission = 'microphone' | 'accessibility';

/** Fixed categories. The backend turns anything else into `unknown`. */
export type SetupBlockReason =
  | 'no_key'
  | 'invalid_key'
  | 'key_not_saved'
  | 'model_not_selected'
  | 'model_not_downloaded'
  | 'model_downloading'
  | 'model_download_failed'
  | 'language_not_supported'
  | 'microphone_permission'
  | 'accessibility_permission'
  | 'shortcut_unavailable'
  | 'settings_not_saved';

export type SetupBlockInput = {
  step: string | null;
  saveFailed: boolean;
  keySaveFailed: boolean;
  /** The user tried to go on without a key. */
  keySkipWarned: boolean;
  missingPermission: CorePermission | null;
  /** The desktop gave Verenu no dictation shortcut. */
  shortcutUnavailable: boolean;
  readiness: TryItReadiness;
};

const readinessReasons: Record<TryItReadiness['kind'], SetupBlockReason | null> = {
  ready: null,
  checking: null,
  'needs-key': 'no_key',
  'key-rejected': 'invalid_key',
  'needs-model': 'model_not_selected',
  'unsupported-language': 'language_not_supported',
  'needs-download': 'model_not_downloaded',
  downloading: 'model_downloading',
  'download-failed': 'model_download_failed',
};

/** What stops the user on this setup step, or null when they can go on. */
export function setupBlockReason(input: SetupBlockInput): SetupBlockReason | null {
  if (input.saveFailed) return 'settings_not_saved';
  switch (input.step) {
    case 'permissions':
      return input.missingPermission ? `${input.missingPermission}_permission` : null;
    case 'api_key':
      if (input.keySaveFailed) return 'key_not_saved';
      if (input.readiness.kind === 'key-rejected') return 'invalid_key';
      if (input.readiness.kind === 'download-failed') return 'model_download_failed';
      return input.keySkipWarned && input.readiness.kind === 'needs-key' ? 'no_key' : null;
    case 'try_it':
      return readinessReasons[input.readiness.kind] ?? (input.shortcutUnavailable ? 'shortcut_unavailable' : null);
    default:
      return null;
  }
}

/**
 * How long the cause must last before it counts. Everyone arrives at the
 * permission step without permissions, so that one gets time to be granted.
 */
export function setupBlockDelayMs(step: string | null): number {
  return step === 'permissions' ? 30_000 : 1_000;
}
