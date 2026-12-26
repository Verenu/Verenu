import { CATALOG, providerDisplayLabel, taskLabel } from './components/settings/models';
import type { SettingsSectionId } from './settingsSections';
import { isAndroid, isLinux } from './platform';
import { feedbackAvailable } from './feedback';

export type SettingsSearchEntry = {
  id: string;
  section: SettingsSectionId;
  label: string;
  description: string;
  target: string;
  fallbackTarget?: string;
  keywords?: string[];
  androidOnly?: boolean;
  desktopOnly?: boolean;
};

export type SettingsSearchRequest = Pick<
  SettingsSearchEntry,
  'section' | 'label' | 'target' | 'fallbackTarget'
> & { nonce: number };

export const settingsSearchNavigation = $state<{ request: SettingsSearchRequest | null }>({
  request: null,
});

let navigationNonce = 0;

export function requestSettingsSearchNavigation(entry: SettingsSearchEntry): void {
  settingsSearchNavigation.request = {
    section: entry.section,
    label: entry.label,
    target: entry.target,
    fallbackTarget: entry.fallbackTarget,
    nonce: ++navigationNonce,
  };
}

export function clearSettingsSearchNavigation(nonce: number): void {
  if (settingsSearchNavigation.request?.nonce === nonce) {
    settingsSearchNavigation.request = null;
  }
}

const BASE_ENTRIES: SettingsSearchEntry[] = [
  { id: 'integrations-github', section: 'integrations', label: 'GitHub contributions', description: 'Connect a GitHub username to compare contributions in Insights', target: 'github-integration', keywords: ['github', 'contributions', 'commits', 'coding', 'account', 'integration'] },
  { id: 'integrations-t3', section: 'integrations', label: 'T3 Code skills', description: 'Pair T3 Code, view shared skills, and refresh spoken skill mentions', target: 't3-integration', keywords: ['t3', 'pairing', 'skills', 'dollar', 'integration', 'refresh'] },
  { id: 'integrations-app-access', section: 'integrations', label: 'Apps that can use dictation', description: 'See which apps have access to Verenu and remove it', target: 'app-access', keywords: ['app access', 'permissions', 'revoke', 'remove access', 'extension', 'agent', 'recording', 'microphone access'] },
  { id: 'integrations-browser-extension', section: 'integrations', label: 'Browser extension', description: 'Let the Verenu extension use dictation in Chrome, Chromium, Brave, Edge, and Vivaldi', target: 'browser-extension', keywords: ['chrome', 'chromium', 'brave', 'edge', 'vivaldi', 'browser', 'extension', 'chatgpt'], desktopOnly: true },
  { id: 'general-hide-pill-offline', section: 'general', label: 'Hide pill when offline', description: 'Keep the Android pill available for local or LAN models', target: 'general-hide-pill-offline', keywords: ['android', 'internet', 'network', 'offline', 'local'], androidOnly: true },
  { id: 'custom-providers', section: 'keys', label: 'Add provider', description: 'Add a built-in, local, or custom compatible provider with its API key', target: 'custom-providers', keywords: ['endpoint', 'anthropic', 'openai compatible', 'xai compatible', 'base url'] },
  { id: 'general-hotkey', section: 'general', label: 'Hotkey', description: 'Hold to record and release to transcribe', target: 'general-hotkey', keywords: ['shortcut', 'keyboard', 'keybind', 'record'] },
  { id: 'general-copy-last', section: 'general', label: 'Copy last dictation', description: 'Copy the previous dictation to the clipboard', target: 'general-copy-last', keywords: ['clipboard', 'shortcut'] },
  { id: 'general-language', section: 'general', label: 'Spoken language', description: 'Choose the language transcription should expect', target: 'general-language', keywords: ['locale', 'speech', 'transcription'] },
  { id: 'general-microphone', section: 'general', label: 'Microphone device', description: 'Choose the microphone used for dictation', target: 'general-microphone', keywords: ['mic', 'input', 'audio'] },
  { id: 'general-appearance', section: 'general', label: 'Appearance mode', description: 'Switch between the system, light, and dark look', target: 'general-appearance', keywords: ['light mode', 'dark mode', 'system theme'] },
  { id: 'appearance-mode', section: 'appearance', label: 'Appearance', description: 'Choose the light, dark, or system look', target: 'appearance-mode', keywords: ['theme', 'light mode', 'dark mode', 'system', 'omarchy', 'look'] },
  { id: 'appearance-accent', section: 'appearance', label: 'Accent color', description: 'Change the color used for actions, highlights, and focus rings', target: 'appearance-accent-card', keywords: ['colour', 'orange', 'brand', 'palette', 'custom color', 'hex', 'highlight'] },
  { id: 'appearance-themes', section: 'appearance', label: 'Themes', description: 'Pick, create, and edit full color themes', target: 'appearance-themes', keywords: ['custom colors', 'hex', 'background color', 'palette', 'create theme', 'theme gallery', 'theme editor', 'saved themes', 'catppuccin', 'nord', 'dracula', 'gruvbox', 'tokyo night'], desktopOnly: true },
  { id: 'appearance-font', section: 'appearance', label: 'Interface font', description: 'Choose the typeface used across Verenu', target: 'appearance-font', keywords: ['typeface', 'font', 'monospace', 'mono', 'system font', 'text style'] },
  { id: 'general-startup', section: 'general', label: 'Start on boot', description: 'Launch Verenu when the computer starts', target: 'general-startup', keywords: ['autostart', 'startup', 'launch'] },
  { id: 'text-cleanup', section: 'text', label: 'Cleanup', description: 'Clean up transcripts after transcription', target: 'text-cleanup', keywords: ['formatting', 'rewrite', 'llm', 'ai'] },
  { id: 'text-voice-commands', section: 'text', label: 'Voice commands', description: 'Say spoken punctuation, line breaks, and scratch that while dictating', target: 'text-voice-commands', keywords: ['voice commands', 'spoken punctuation', 'punctuation', 'new line', 'line break', 'new paragraph', 'scratch that', 'delete that', 'commands'] },
  { id: 'text-spacing', section: 'text', label: 'Smart spacing and capitalization', description: 'Adjust inserted text using the cursor context', target: 'text-spacing', keywords: ['caps', 'capitalization', 'punctuation'] },
  { id: 'text-caps-lock', section: 'text', label: 'Automatic caps lock detection', description: 'Output dictation in uppercase while Caps Lock is on', target: 'text-caps-lock', keywords: ['uppercase', 'capitalization'] },
  { id: 'general-legacy', section: 'general', label: 'Legacy pages', description: 'Restore App Mappings, Dictionary, and Snippets pages', target: 'general-legacy', keywords: ['dictionary', 'snippets', 'app mappings'] },

  { id: 'keys-groq', section: 'keys', label: 'Groq API key', description: 'Save or remove the key used for Groq models', target: 'api-key-groq', fallbackTarget: 'custom-providers', keywords: ['whisper', 'qwen'] },
  { id: 'keys-openai', section: 'keys', label: 'OpenAI API key', description: 'Save or remove the key used for OpenAI models', target: 'api-key-openai', fallbackTarget: 'custom-providers', keywords: ['gpt', 'whisper'] },
  { id: 'keys-google', section: 'keys', label: 'Gemini API key', description: 'Save or remove the key used for Gemini models', target: 'api-key-google', fallbackTarget: 'custom-providers', keywords: ['google'] },
  { id: 'keys-assemblyai', section: 'keys', label: 'AssemblyAI API key', description: 'Save or remove the key used for AssemblyAI models', target: 'api-key-assemblyai', fallbackTarget: 'custom-providers', keywords: ['universal'] },
  { id: 'keys-openrouter', section: 'keys', label: 'OpenRouter API key', description: 'Save or remove the key used for OpenRouter models', target: 'api-key-openrouter', fallbackTarget: 'custom-providers', keywords: ['router', 'gateway'] },
  { id: 'keys-xai', section: 'keys', label: 'xAI API key', description: 'Save or remove the key used for xAI Grok models', target: 'api-key-xai', fallbackTarget: 'custom-providers', keywords: ['grok'] },

  { id: 'models-presets', section: 'models', label: 'Model presets', description: 'Apply a recommended model configuration', target: 'model-presets', keywords: ['recommended', 'balanced', 'local', 'cloud'] },
  { id: 'models-advanced', section: 'models', label: 'Advanced models', description: 'Choose specific models, fallbacks, prompts, and downloads', target: 'advanced-models', keywords: ['custom', 'fallback', 'download'] },
  { id: 'models-transcription', section: 'models', label: 'Transcription models', description: 'Choose the model used to turn speech into text', target: 'models-transcription', fallbackTarget: 'advanced-models', keywords: ['speech to text', 'stt', 'voice'] },
  { id: 'models-cleanup', section: 'models', label: 'Cleanup models', description: 'Choose the model used to clean and format text', target: 'models-cleanup', fallbackTarget: 'advanced-models', keywords: ['llm', 'rewrite', 'prompt'] },
  { id: 'models-strategy', section: 'models', label: 'Transcription strategy', description: 'Use one model or compare two models', target: 'models-strategy', fallbackTarget: 'advanced-models', keywords: ['single model', 'dual model', 'fallback'] },
  { id: 'models-memory', section: 'models', label: 'Memory policy', description: 'Control when idle local models unload', target: 'models-memory', keywords: ['ram', 'unload', 'local'] },
  { id: 'models-folder', section: 'models', label: 'Models folder', description: 'Open the folder containing local models', target: 'models-folder', keywords: ['files', 'downloads', 'storage'] },

  { id: 'privacy-analytics', section: 'privacy', label: 'Product analytics', description: 'Share pseudonymous usage analytics to help improve Verenu', target: 'privacy-analytics', keywords: ['telemetry', 'posthog', 'usage', 'tracking', 'opt out'] },
  { id: 'privacy-service-checks', section: 'privacy', label: 'Verenu service checks', description: 'Control background provider and service health requests', target: 'privacy-service-checks', keywords: ['network', 'status', 'api.verenu.com'] },
  { id: 'text-learning', section: 'text', label: 'Auto-learn corrections', description: 'Add confirmed corrections to the dictionary automatically, and review recent activity', target: 'text-learning', keywords: ['dictionary', 'corrections', 'auto learn', 'on-device learning', 'activity'] },
  { id: 'privacy-history', section: 'privacy', label: 'Transcription history', description: 'Choose how long past dictations are kept', target: 'privacy-history', keywords: ['retention', 'delete', 'storage'] },
  { id: 'privacy-cache', section: 'privacy', label: 'Cleanup cache', description: 'Turn caching of cleaned text on or off, and clear stored results', target: 'privacy-cache', keywords: ['storage', 'clear'] },
  { id: 'privacy-export', section: 'privacy', label: 'Export backup', description: 'Save a backup of Verenu data', target: 'privacy-backup', keywords: ['backup', 'download', 'data'] },
  { id: 'privacy-import', section: 'privacy', label: 'Import backup', description: 'Restore Verenu data from a backup', target: 'privacy-backup', keywords: ['backup', 'restore', 'data'] },

  { id: 'audio-gain', section: 'advanced', label: 'Microphone gain', description: 'Set the target level for automatic speech gain', target: 'audio-gain', keywords: ['mic', 'volume', 'input', 'clipping', 'quiet'] },
  { id: 'audio-system-mute', section: 'advanced', label: isLinux && !isAndroid ? 'Volume of audio while dictating' : 'Mute system audio', description: 'Adjust computer audio while dictating', target: 'audio-system-mute', keywords: ['windows', 'macos', 'linux', 'sound', 'mute', 'speaker'] },
  { id: 'audio-exclusive', section: 'advanced', label: 'Exclusive microphone access', description: 'Reserve the microphone for Verenu while dictating', target: 'audio-exclusive', keywords: ['mic', 'input', 'other apps'] },
  { id: 'audio-pause-media', section: 'advanced', label: 'Pause media while dictating', description: 'Pause and resume active media around dictation', target: 'audio-pause-media', keywords: ['music', 'video', 'windows', 'linux', 'mpris', 'playback'] },
  { id: 'sub-apps-shortcut', section: 'subapps', label: 'Sub-app capture shortcut', description: 'Change the shortcut that saves the focused window as a sub-app', target: 'sub-apps-shortcut', keywords: ['sub-app', 'subapp', 'capture', 'shortcut', 'hotkey', 'window', 'discord', 'slack'] },
  { id: 'audio-mic-mute-button', section: 'advanced', label: 'Use microphone mute button for dictation', description: 'Mute then unmute the selected mic to toggle hands-free dictation', target: 'audio-mic-mute-button', keywords: ['windows', 'linux', 'pipewire', 'mute', 'microphone', 'handsfree', 'button'] },
  { id: 'audio-noise', section: 'advanced', label: 'Noise reduction', description: 'Suppress background noise before transcription', target: 'audio-noise', keywords: ['rnnoise', 'background', 'mic'] },
  { id: 'audio-sounds', section: 'advanced', label: 'Sound effects volume', description: 'Set the volume of dictation chimes', target: 'audio-sounds', keywords: ['chime', 'sound', 'mute'] },

  { id: 'sync-this-device', section: 'sync', label: 'This device', description: 'Rename this device and manage its sync identity', target: 'sync-this-device', keywords: ['device name', 'lan'] },
  { id: 'sync-paired', section: 'sync', label: 'Paired devices', description: 'View, sync, or remove paired devices', target: 'sync-paired', keywords: ['lan', 'remove', 'sync now'] },
  { id: 'sync-nearby', section: 'sync', label: 'Nearby devices', description: 'Find and pair another Verenu device', target: 'sync-nearby', keywords: ['lan', 'pair', 'network'] },
  { id: 'sync-muting', section: 'sync', label: 'Synchronous muting', description: 'Mute paired devices during dictation', target: 'sync-muting', keywords: ['mute', 'mute paired devices', 'dictation', 'audio', 'tailscale', 'lan'] },

  { id: 'about-version', section: 'about', label: 'Version', description: 'View the installed Verenu version', target: 'about-version', keywords: ['release', 'build'] },
  { id: 'about-license', section: 'about', label: 'License', description: 'View the Verenu software license', target: 'about-license', keywords: ['mit', 'open source'] },
  ...(feedbackAvailable
    ? [{ id: 'about-feedback', section: 'about' as const, label: 'Feedback', description: 'Report a problem in a short browser form', target: 'about-feedback', keywords: ['bug', 'broken', 'issue', 'help', 'support', 'contact'] }]
    : []),
  { id: 'about-website', section: 'about', label: 'Website', description: 'Open the Verenu website', target: 'about-website', keywords: ['link'] },
  { id: 'about-source', section: 'about', label: 'Source', description: 'Open the Verenu source code', target: 'about-source', keywords: ['github', 'repository'] },
  { id: 'about-setup', section: 'about', label: 'Setup', description: 'Run onboarding again', target: 'about-setup', keywords: ['onboarding', 'provider', 'defaults'] },
  { id: 'about-updates', section: 'about', label: 'Updates', description: 'Check for a newer Verenu release', target: 'about-updates', keywords: ['upgrade', 'release'] },
  { id: 'about-beta', section: 'about', label: 'Beta updates', description: 'Receive early prerelease builds from master', target: 'about-beta', keywords: ['preview', 'development'] },

  { id: 'permissions-macos', section: 'permissions', label: 'macOS permissions', description: 'Manage microphone, accessibility, and Keychain access', target: 'permissions', keywords: ['microphone', 'accessibility', 'keychain'] },
  { id: 'apps-mappings', section: 'apps', label: 'App mappings', description: 'Configure per-app cleanup and tone overrides', target: 'apps-mappings', keywords: ['applications', 'tone', 'legacy'] },

  { id: 'sync-devices', section: 'sync', label: 'LAN device sync', description: 'Pair nearby devices and configure device sync', target: 'sync-paired', keywords: ['network', 'pairing'] },
  { id: 'developer-setup', section: 'developer', label: 'Force setup on launch', description: 'Show onboarding every time Verenu starts', target: 'developer-setup', keywords: ['onboarding', 'startup'] },
  { id: 'developer-ruin-accessibility', section: 'developer', label: 'Ruin accessibility', description: 'Dump diagnostics into the accessibility tree for agent SnapShots', target: 'developer-ruin-accessibility', keywords: ['a11y', 'snapshot', 'debug', 'agent', 't3'] },
  { id: 'developer-logs', section: 'developer', label: 'Real-time logs', description: 'View the current diagnostic log stream', target: 'developer-logs', keywords: ['debug', 'logging'] },
  { id: 'developer-dictation-archive', section: 'developer', label: 'Dictation archive', description: 'Keep a full local record of every dictation', target: 'developer-dictation-archive', keywords: ['log', 'record', 'benchmark', 'audio', 'export', 'prompt'] },
  { id: 'developer-benchmark', section: 'developer', label: 'Cleanup benchmark', description: 'Label dictations for testing cleanup prompts', target: 'developer-benchmark', keywords: ['prompt', 'flag', 'bad', 'cases', 'test'] },
  { id: 'developer-download-logs', section: 'developer', label: 'Download logs', description: 'Save session logs to the Downloads folder', target: 'developer-download-logs', keywords: ['debug', 'export'] },
  { id: 'developer-status', section: 'developer', label: 'Provider status check', description: 'Fetch and inspect the provider status response', target: 'developer-status', keywords: ['api', 'health'] },
  { id: 'developer-simulations', section: 'developer', label: 'UI simulations', description: 'Preview outage and offline notices', target: 'developer-simulations', keywords: ['test', 'notice'] },
  { id: 'developer-notifications', section: 'developer', label: 'System notification test', description: 'Send and test a native notification', target: 'developer-notifications', keywords: ['toast', 'test'] },
  { id: 'developer-installer', section: 'developer', label: 'Installer test', description: 'Test the installer update flow', target: 'developer-installer', keywords: ['update', 'release'] },
];

const MODEL_ENTRIES: SettingsSearchEntry[] = CATALOG.flatMap((model) =>
  model.tasks.map((task) => ({
    id: `model-${task}-${model.provider}-${model.id}`,
    section: 'models' as const,
    label: model.label,
    description: `${providerDisplayLabel(model.provider)} ${taskLabel(task).toLowerCase()} model`,
    target: `models-${task}`,
    fallbackTarget: 'advanced-models',
    keywords: [model.id, model.provider, providerDisplayLabel(model.provider), task, ...model.tags],
  })),
);

const ANDROID_ENTRIES: SettingsSearchEntry[] = [
  { id: 'general-pill-position', section: 'general', label: 'Pill position', description: 'Choose where the dictation pill appears around the keyboard', target: 'general-pill-position', keywords: ['pill', 'overlay', 'button', 'keyboard', 'top', 'left', 'right', 'camera', 'punch hole'], androidOnly: true },
  { id: 'general-cover-keyboard-mic', section: 'general', label: "Cover the keyboard's mic button", description: "Sit the pill over the keyboard's own voice-typing button", target: 'general-cover-keyboard-mic', keywords: ['pill', 'overlay', 'gboard', 'voice typing', 'dictation key', 'microphone'], androidOnly: true },
];

export const SETTINGS_SEARCH_ENTRIES: readonly SettingsSearchEntry[] = [
  ...BASE_ENTRIES,
  ...ANDROID_ENTRIES,
  ...MODEL_ENTRIES,
];

function normalize(value: string): string {
  return value
    .toLowerCase()
    .replace(/&/g, ' and ')
    .replace(/[^a-z0-9]+/g, ' ')
    .trim()
    .replace(/\s+/g, ' ');
}

function scoreEntry(entry: SettingsSearchEntry, query: string, tokens: string[]): number {
  const label = normalize(entry.label);
  const description = normalize(entry.description);
  const keywords = normalize(entry.keywords?.join(' ') ?? '');
  const haystack = `${label} ${description} ${keywords}`;
  if (!tokens.every((token) => haystack.includes(token))) return -1;

  if (label === query) return 120;
  if (label.startsWith(query)) return 100;
  if (label.includes(query)) return 80;
  if (keywords.includes(query)) return 55;
  return 35;
}

export function searchSettings(
  rawQuery: string,
  visibleSections: readonly SettingsSectionId[],
  limit = 24,
  android = isAndroid,
): SettingsSearchEntry[] {
  const query = normalize(rawQuery);
  if (!query) return [];
  const tokens = query.split(' ');
  const visible = new Set(visibleSections);

  return SETTINGS_SEARCH_ENTRIES
    .filter((entry) => (android ? !entry.desktopOnly : !entry.androidOnly))
    .map((entry) => ({ entry, score: visible.has(entry.section) ? scoreEntry(entry, query, tokens) : -1 }))
    .filter((result) => result.score >= 0)
    .sort((a, b) => b.score - a.score || a.entry.label.localeCompare(b.entry.label))
    .slice(0, limit)
    .map((result) => result.entry);
}
