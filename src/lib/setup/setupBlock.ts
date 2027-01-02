import type { TryItReadiness } from './tryItReadiness';

export type SetupReadiness = TryItReadiness | { kind: 'needs-engine' };
export type CorePermission = 'microphone' | 'accessibility';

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
  missingPermission: CorePermission | null;
  shortcutUnavailable: boolean;
  readiness: SetupReadiness;
};

const readinessReasons: Record<SetupReadiness['kind'], SetupBlockReason | null> = {
  ready: null,
  checking: null,
  'needs-key': 'no_key',
  'key-rejected': 'invalid_key',
  'needs-engine': 'model_not_selected',
  'needs-model': 'model_not_selected',
  'unsupported-language': 'language_not_supported',
  'needs-download': 'model_not_downloaded',
  downloading: 'model_downloading',
  'download-failed': 'model_download_failed',
};

export function setupBlockReason(input: SetupBlockInput): SetupBlockReason | null {
  if (input.saveFailed) return 'settings_not_saved';
  switch (input.step) {
    case 'permissions':
      return input.missingPermission ? `${input.missingPermission}_permission` : null;
    case 'api_key':
      if (input.keySaveFailed) return 'key_not_saved';
      if (input.readiness.kind === 'key-rejected') return 'invalid_key';
      return null;
    case 'try_it':
      return readinessReasons[input.readiness.kind] ?? (input.shortcutUnavailable ? 'shortcut_unavailable' : null);
    default:
      return null;
  }
}

export function setupBlockDelayMs(step: string | null): number {
  return step === 'permissions' ? 30_000 : 1_000;
}
