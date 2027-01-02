import { invoke } from './tauri';
import { classifyIpcError } from './errors';
import type { TranscriptionLanguageCode } from './transcriptionLanguages';
import type { CustomTheme, SavedTheme } from './customTheme';
import type { PillEdge } from './pill/edge';

export const SETTINGS_SAVE_ERROR_EVENT = 'verenu:setting-save-error';

export type ProviderId =
  | 'groq'
  | 'openai'
  | 'google'
  | 'assemblyai'
  | 'openrouter'
  | 'xai'
  | 'apple-intelligence'
  | `custom:${string}`
  | 'local';
export type ProviderModelMap = Record<ProviderId, string[]>;
export type ToneId = 'casual' | 'formal' | 'very_casual';
export type CleanupIntensity = 'none' | 'rules' | 'light' | 'medium' | 'high';
export type HistoryRetention = '7 days' | '30 days' | '90 days' | 'Forever';
export type AppearanceMode = 'system' | 'light' | 'dark' | 'omarchy' | 'custom';
export type InterfaceFont = 'default' | 'system' | 'mono';

export type AndroidPillScreenPosition =
  | 'screen-top-left'
  | 'screen-top'
  | 'screen-top-right'
  | 'screen-left'
  | 'screen-right'
  | 'screen-bottom-left'
  | 'screen-bottom'
  | 'screen-bottom-right'
  | 'punch-hole'
  /** Where the user dropped the pill: x and y from 0 (left, top) to 1. */
  | `free:${number},${number}`;

export type AndroidPillPosition =
  /** Right above or below the text field. */
  | 'field'
  | 'keyboard-left'
  | 'keyboard-right'
  | AndroidPillScreenPosition;

export const ANDROID_PILL_SCREEN_POSITION_OPTIONS: { id: AndroidPillScreenPosition; label: string }[] = [
  { id: 'screen-top-left', label: 'Top left' },
  { id: 'screen-top', label: 'Top center' },
  { id: 'screen-top-right', label: 'Top right' },
  { id: 'screen-left', label: 'Middle left' },
  { id: 'screen-right', label: 'Middle right' },
  { id: 'screen-bottom-left', label: 'Bottom left' },
  { id: 'screen-bottom', label: 'Bottom center' },
  { id: 'screen-bottom-right', label: 'Bottom right' },
  { id: 'punch-hole', label: 'Under the camera' },
];

/** A first spot for "Where I drop it": the right edge, a third of the way down. */
const ANDROID_PILL_FIRST_DROP: AndroidPillScreenPosition = 'free:1.0000,0.3500';
const FREE_SPOT = /^free:[01](\.\d+)?,[01](\.\d+)?$/;

/** What the Pill position menu shows. `mic` and `free` stand for a switch and a dropped spot. */
export type AndroidPillPlace = 'mic' | 'free' | AndroidPillPosition;

export function androidPillPlace(position: string | null | undefined, fallback: AndroidPillPosition): AndroidPillPlace {
  if (position && FREE_SPOT.test(position)) return 'free';
  return ANDROID_PILL_POSITION_OPTIONS.find((option) => option.id === position)?.id ?? fallback;
}

/** The value to save for a menu choice. Keeps a spot the user already chose. */
export function androidPillPosition<P extends AndroidPillPosition>(place: P | 'free', current: P): P {
  if (place !== 'free') return place;
  return FREE_SPOT.test(current) ? current : (ANDROID_PILL_FIRST_DROP as P);
}

export const ANDROID_PILL_POSITION_OPTIONS: { id: AndroidPillPosition; label: string }[] = [
  { id: 'field', label: 'Next to the text field' },
  { id: 'keyboard-left', label: 'Above keyboard, left' },
  { id: 'keyboard-right', label: 'Above keyboard, right' },
  ...ANDROID_PILL_SCREEN_POSITION_OPTIONS,
];

export const DEFAULT_ANDROID_PILL_POSITION: AndroidPillPosition = 'field';
export const DEFAULT_ANDROID_PILL_DOCK_POSITION: AndroidPillScreenPosition = 'screen-bottom';
export type LocalModelMemoryPolicy =
  | 'keep_loaded'
  | 'unload_after_5m'
  | 'unload_after_15m'
  | 'unload_immediately';
export type { TranscriptionLanguageCode } from './transcriptionLanguages';

export interface AppMapping {
  exe: string;
  profile: string;
  name?: string;
  cleanup_intensity?: CleanupIntensity;
}

export type SettingsValueMap = {
  autostart_enabled: boolean;
  hotkey: string[];
  custom_providers: import('./customProviders.svelte').CustomProvider[];
  transcription_provider: ProviderId;
  transcription_language: TranscriptionLanguageCode;
  cleanup_provider: ProviderId;
  transcription_model: string;
  cleanup_model: string;
  transcription_models_by_provider: ProviderModelMap;
  cleanup_models_by_provider: ProviderModelMap;
  transcription_default_model: string;
  cleanup_default_model: string;
  transcription_fallback_models: string[];
  dual_transcription_enabled: boolean;
  model_selection_mode: 'manual' | 'fastest' | 'balanced' | 'quality';
  model_picker: import('./components/settings/desktopModels/picker').PickerSettings | null;
  analytics_enabled: boolean;
  cleanup_fallback_models: string[];
  cleanup_enabled: boolean;
  voice_commands_enabled: boolean;
  cleanup_cache_enabled: boolean;
  default_tone: ToneId;
  cleanup_intensity: CleanupIntensity;
  app_mappings: AppMapping[];
  noise_reduction: boolean;
  nvidia_reuse_enabled: boolean;
  nvidia_reuse_realtime_enabled: boolean;
  echo_cancellation: boolean;
  duck_audio: boolean;
  duck_target: number;
  duck_fade_down_ms: number;
  duck_fade_up_ms: number;
  duck_fade_down_curve: 'linear' | 'smooth';
  duck_fade_up_curve: 'linear' | 'smooth';
  mute_audio: boolean;
  mic_mute_button_dictation: boolean;
  exclusive_mic: boolean;
  pause_media_during_dictation: boolean;
  play_start_stop_sounds: boolean;
  sound_effects_volume: number;
  mic_gain: number;
  setup_complete: boolean;
  setup_progress: import('./setup/setupProgress').SetupProgress | null;
  force_setup_on_launch: boolean;
  ruin_accessibility: boolean;
  dev_mode_on_startup: boolean;
  dictation_archive_enabled: boolean;
  dictation_archive_audio_enabled: boolean;
  auto_learn_enabled: boolean;
  contextual_formatting_enabled: boolean;
  contextual_caps_enabled: boolean;
  auto_spacing_enabled: boolean;
  caps_lock_uppercase_enabled: boolean;
  clipboard_phrase_enabled: boolean;
  clipboard_phrase: string;
  send_phrase_enabled: boolean;
  send_phrase: string;
  history_retention: HistoryRetention;
  github_username: string;
  local_model_memory_policy: LocalModelMemoryPolicy;
  microphone_device: string | null;
  update_dismissed_version: string | null;
  update_notified_version: string | null;
  last_seen_version: string | null;
  /** Home's offer of context groups got an answer, or ended. Synced between devices. */
  group_suggestion_done: boolean;
  /** When this device first showed that offer, as an ISO time. */
  group_suggestion_shown_at: string | null;
  beta_updates_enabled: boolean;
  verenu_service_checks_enabled: boolean;
  model_details_online: boolean;
  local_model_downloads_enabled: boolean;
  appearance_mode: AppearanceMode;
  sub_app_capture_hotkey: string | null;
  linux_cancel_key: string | null;
  linux_handsfree_key: string | null;
  accent_color: string | null;
  custom_theme: CustomTheme | null;
  custom_themes: SavedTheme[] | null;
  interface_font: InterfaceFont;
  nightly_art_enabled: boolean;
  pill_edge: PillEdge;
  /** Shows the pill in a web page instead of drawing it natively. */
  web_pill: boolean;
  android_pill_position: AndroidPillPosition;
  android_pill_dock_position: AndroidPillScreenPosition;
  android_pill_cover_keyboard_mic: boolean;
  android_pill_hide_offline: boolean;
  advanced_model_ui: boolean;
  cleanup_prompt_override: string;
  style_prompt_instructions: Partial<Record<Exclude<CleanupIntensity, 'none'> | ToneId, string>>;
  provider_model_cache: Record<string, unknown>;
  legacy_features_enabled: boolean;
  sync_enabled: boolean;
  /** Asks the other devices to be silent during a dictation here. */
  sync_muting_enabled: boolean;
  /** Lets the other devices silence this one. */
  sync_mute_allowed: boolean;
  /** Pauses what plays while another device silences this one, instead of only muting it. On when missing. */
  sync_pause_media: boolean;
  sync_peer_addresses: Record<string, string> | null;
  sync_discovered_routes: Record<string, string[]> | null;
};

type SettingKey = keyof SettingsValueMap;
export type WritableSettingKey = Exclude<SettingKey, 'sync_peer_addresses' | 'sync_discovered_routes'>;

export type SettingsSnapshot = {
  [K in Exclude<SettingKey, 'app_mappings' | 'setup_complete'>]?: SettingsValueMap[K] | null;
};

export function loadSettingsSnapshot(): Promise<SettingsSnapshot> {
  return invoke<SettingsSnapshot>('get_all_settings');
}

type BooleanSettingKey = {
  [K in WritableSettingKey]: SettingsValueMap[K] extends boolean ? K : never;
}[WritableSettingKey];

export function booleanSettingHandler(
  key: BooleanSettingKey,
  update: (value: boolean) => void,
  failed: () => void,
) {
  return async (value: boolean) => {
    update(value);
    try {
      await saveSetting(key, value);
    } catch (err) {
      update(!value);
      failed();
      console.error(`save ${key} failed:`, err);
    }
  };
}

const readinessSettingKeys = new Set<WritableSettingKey>([
  'transcription_default_model', 'cleanup_default_model',
  'transcription_provider', 'cleanup_provider',
  'transcription_model', 'cleanup_model',
  'transcription_fallback_models', 'cleanup_fallback_models',
  'cleanup_enabled', 'cleanup_intensity', 'dual_transcription_enabled', 'custom_providers',
]);

export function saveSetting<K extends WritableSettingKey>(key: K, value: SettingsValueMap[K]) {
  return finishSettingSave(key, invoke('save_setting', { key, value }));
}

export function saveSettingIfUnchanged<K extends WritableSettingKey>(key: K, value: SettingsValueMap[K], expected: Record<string, unknown>) {
  return finishSettingSave(key, invoke('save_setting_if_unchanged', { key, value, expected }));
}

export async function saveSettingOverBaseline<K extends WritableSettingKey>(baseline: SettingsSnapshot | null, key: K, value: SettingsValueMap[K]) {
  if (!baseline) throw new Error('Settings are still loading.');
  const keys: WritableSettingKey[] = key === 'contextual_formatting_enabled'
    ? ['contextual_formatting_enabled', 'contextual_caps_enabled', 'auto_spacing_enabled'] : [key];
  const expected = Object.fromEntries(keys.map(name => [name, baseline[name as keyof SettingsSnapshot] ?? null]));
  try {
    await saveSettingIfUnchanged(key, value, expected);
    for (const name of keys) Object.assign(baseline, { [name]: value });
  } catch (error) {
    if (String(error).includes('Settings changed while you were editing')) {
      window.dispatchEvent(new CustomEvent('verenu:agent-settings-changed', { detail: keys }));
    }
    throw error;
  }
}

function finishSettingSave(key: WritableSettingKey, request: Promise<unknown>) {
  return request.then((result) => {
    if (typeof window !== 'undefined' && readinessSettingKeys.has(key)) {
      window.dispatchEvent(new CustomEvent('verenu:setting-saved', { detail: { key } }));
    }
    return result;
  }).catch((error) => {
    const classified = classifyIpcError(error);
    if (typeof window !== 'undefined') {
      window.dispatchEvent(new CustomEvent(SETTINGS_SAVE_ERROR_EVENT, {
        detail: `Could not save this setting. ${classified.message}`,
      }));
    }
    throw error;
  });
}
