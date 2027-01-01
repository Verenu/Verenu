import { CATALOG, providerDisplayLabel, taskLabel } from './components/settings/models';
import type { SettingsSectionId } from './settingsSections';
import { hasNativePill, isAndroid, isLinux, isMac, isWindows } from './platform';
import { feedbackAvailable } from './feedback';
import { nightlyArtOffered } from './nightlyArt/availability';

export type SettingsSearchEntry = {
  id: string;
  section: SettingsSectionId;
  label: string;
  description: string;
  target: string;
  fallbackTarget?: string;
  keywords?: string[];
  /** Names this setting had in earlier versions. They match like the current label. */
  formerly?: string[];
  androidOnly?: boolean;
  desktopOnly?: boolean;
  /** Listed only while this says the setting is on its page. */
  offered?: () => boolean;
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
  { id: 'integrations-agent', section: 'integrations', label: 'Set up with your agent', description: 'Copy a prompt for Claude Code, Codex or another agent', target: 'agent-setup', keywords: ['ai agent', 'prompt', 'skill', 'claude code', 'codex', 'automatic setup'], desktopOnly: true },
  { id: 'integrations-extension', section: 'integrations', label: 'Verenu for Browsers', description: "Dictate with a website's own microphone button", target: 'browser-extension', keywords: ['browser extension', 'add-on', 'chrome extension', 'website', 'install extension'], desktopOnly: true },
  { id: 'integrations-github', section: 'integrations', label: 'GitHub contributions', description: 'Connect a GitHub username to compare contributions in Insights', target: 'github-integration', keywords: ['github', 'contributions', 'commits', 'coding', 'account', 'integration', 'private', 'sign in', 'sign out', 'login'] },
  { id: 'integrations-t3', section: 'integrations', label: 'T3 Code skills', description: 'Pair T3 Code, view shared skills, and refresh spoken skill mentions', target: 't3-integration', keywords: ['t3', 'pairing', 'skills', 'dollar', 'integration', 'refresh'] },
  { id: 'integrations-app-access', section: 'integrations', label: 'Apps that can use dictation', description: 'See which apps have access to Verenu and remove it', target: 'app-access', keywords: ['app access', 'permissions', 'revoke', 'remove access', 'extension', 'agent', 'recording', 'microphone access'] },
  { id: 'integrations-browser-apps', section: 'integrations', label: 'Browser apps', description: 'Choose which apps in your browser may ask to use dictation', target: 'browser-apps', keywords: ['chrome', 'chromium', 'brave', 'edge', 'vivaldi', 'browser', 'app id'], desktopOnly: true },
  { id: 'general-hide-pill-offline', section: 'general', label: 'Hide pill when offline', description: 'Keep the Android pill available for local or LAN models', target: 'general-hide-pill-offline', keywords: ['android', 'internet', 'network', 'offline', 'local'], androidOnly: true },
  { id: 'custom-providers', section: 'models', label: 'Add another service', description: 'Ollama, LM Studio, Anthropic, or any compatible address', target: 'custom-providers', keywords: ['endpoint', 'anthropic', 'mistral', 'deepseek', 'openai compatible', 'xai compatible', 'base url', 'self hosted', 'provider'], formerly: ['Add provider', 'Custom provider'], desktopOnly: true },
  { id: 'general-hotkey', section: 'general', label: 'Hotkey', description: 'Hold to record and release to transcribe', target: 'general-hotkey', keywords: ['shortcut', 'keyboard', 'keybind', 'record', 'push to talk', 'start dictating', 'change key'] },
  { id: 'general-copy-last', section: 'general', label: 'Copy last dictation', description: 'Copy the previous dictation to the clipboard', target: 'general-copy-last', keywords: ['clipboard', 'shortcut', 'paste again', 'lost text'], desktopOnly: true },
  ...(isLinux && !isAndroid ? [
    { id: 'general-cancel-key', section: 'general' as const, label: 'Cancel dictation', description: 'Choose the key that discards a recording', target: 'general-cancel-key', keywords: ['escape', 'stop', 'shortcut', 'discard', 'key'] },
    { id: 'general-handsfree-key', section: 'general' as const, label: 'Switch to hands-free', description: 'Choose the key that keeps recording after you let go', target: 'general-handsfree-key', keywords: ['handsfree', 'space', 'lock', 'shortcut', 'key'] },
  ] : []),
  { id: 'general-language', section: 'general', label: 'Spoken language', description: 'Choose the language you speak', target: 'general-language', keywords: ['locale', 'speech', 'transcription', 'accent', 'translate', 'wrong language'] },
  { id: 'general-microphone', section: 'general', label: 'Input device', description: 'Choose the microphone used for dictation', target: 'general-microphone', keywords: ['mic', 'input', 'audio', 'headset', 'not hearing me'], formerly: ['Microphone device'] },
  { id: 'appearance-mode', section: 'appearance', label: 'Appearance', description: 'Choose the light, dark, or system look', target: 'appearance-mode', keywords: ['theme', 'light mode', 'dark mode', 'system theme', 'omarchy', 'look'], formerly: ['Appearance mode'] },
  { id: 'appearance-accent', section: 'appearance', label: 'Accent color', description: 'Change the color used for actions, highlights, and focus rings', target: 'appearance-accent-card', keywords: ['colour', 'orange', 'brand', 'palette', 'custom color', 'hex', 'highlight'] },
  { id: 'appearance-themes', section: 'appearance', label: 'Themes', description: 'Pick, create, and edit full color themes', target: 'appearance-themes', keywords: ['custom colors', 'hex', 'background color', 'palette', 'create theme', 'theme gallery', 'theme editor', 'saved themes', 'catppuccin', 'nord', 'dracula', 'gruvbox', 'tokyo night'], desktopOnly: true },
  { id: 'appearance-pill-edge', section: 'appearance', label: 'Pill position', description: 'Put the dictation pill at the bottom, top, left, or right of the screen', target: 'appearance-pill-edge', keywords: ['pill', 'overlay', 'position', 'edge', 'side', 'top', 'bottom', 'left', 'right', 'move'], desktopOnly: true },
  { id: 'appearance-font', section: 'appearance', label: 'Interface font', description: 'Choose the typeface used across Verenu', target: 'appearance-font', keywords: ['typeface', 'font', 'monospace', 'mono', 'system font', 'text style'] },
  { id: 'appearance-nightly-art', section: 'appearance', label: 'Nightly art', description: 'Show a night scene behind the logo in the sidebar', target: 'appearance-nightly-art', keywords: ['moon', 'lake', 'picture', 'background', 'sidebar', 'nightly', 'beta tag'], desktopOnly: true, offered: nightlyArtOffered },
  { id: 'general-startup', section: 'general', label: 'Open at startup', description: 'Start Verenu when you log in', target: 'general-startup', keywords: ['autostart', 'launch', 'boot', 'login'], formerly: ['Start on boot'], desktopOnly: true },
  { id: 'text-cleanup', section: 'text', label: 'Cleanup', description: 'Remove filler words and fix punctuation before text is typed', target: 'text-cleanup', keywords: ['formatting', 'rewrite', 'llm', 'ai', 'filler', 'um', 'grammar', 'raw transcript'] },
  { id: 'text-voice-commands', section: 'text', label: 'Voice commands', description: 'Say spoken punctuation, line breaks, and scratch that while dictating', target: 'text-voice-commands', keywords: ['voice commands', 'spoken punctuation', 'punctuation', 'new line', 'line break', 'new paragraph', 'scratch that', 'delete that', 'commands'] },
  { id: 'text-send-phrase', section: 'text', label: 'Press Enter when I say', description: 'End a dictation with a phrase of your own to send it', target: 'text-send-phrase', keywords: ['send', 'send it', 'submit', 'enter', 'return', 'okay send it', 'voice commands', 'phrase', 'chat'], desktopOnly: true },
  { id: 'text-spacing', section: 'text', label: 'Smart spacing and capitalization', description: 'Adjust inserted text using the cursor context', target: 'text-spacing', keywords: ['caps', 'capitalization', 'punctuation', 'capital letters', 'extra space'], formerly: ['Contextual formatting', 'Auto spacing', 'Contextual caps'] },
  { id: 'text-caps-lock', section: 'text', label: 'Capitals while Caps Lock is on', formerly: ['Automatic caps lock detection'], description: 'Output dictation in uppercase while Caps Lock is on', target: 'text-caps-lock', keywords: ['uppercase', 'capitalization'], desktopOnly: true },
  { id: 'general-legacy', section: 'general', label: 'Legacy pages', description: 'Restore App Mappings, Dictionary, and Snippets pages', target: 'general-legacy', keywords: ['old pages'], formerly: ['App Mappings', 'Dictionary', 'Snippets'] },

  { id: 'api-keys', section: 'models', label: 'API keys', description: 'Connect a service, or replace or remove its key', target: 'models-status', keywords: ['password', 'token', 'connect'] },
  { id: 'keys-groq', section: 'models', label: 'Groq API key', description: 'Connect Groq, or replace or remove its key', target: 'api-key-groq', fallbackTarget: 'custom-providers', keywords: ['whisper', 'qwen'] },
  { id: 'keys-openai', section: 'models', label: 'OpenAI API key', description: 'Connect OpenAI, or replace or remove its key', target: 'api-key-openai', fallbackTarget: 'custom-providers', keywords: ['gpt', 'whisper'] },
  { id: 'keys-google', section: 'models', label: 'Gemini API key', description: 'Connect Gemini, or replace or remove its key', target: 'api-key-google', fallbackTarget: 'custom-providers', keywords: ['google'] },
  { id: 'keys-assemblyai', section: 'models', label: 'AssemblyAI API key', description: 'Connect AssemblyAI, or replace or remove its key', target: 'api-key-assemblyai', fallbackTarget: 'custom-providers', keywords: ['universal'] },
  { id: 'keys-openrouter', section: 'models', label: 'OpenRouter API key', description: 'Connect OpenRouter, or replace or remove its key', target: 'api-key-openrouter', fallbackTarget: 'custom-providers', keywords: ['router', 'gateway'] },
  { id: 'keys-xai', section: 'models', label: 'xAI API key', description: 'Connect xAI, or replace or remove its key', target: 'api-key-xai', fallbackTarget: 'custom-providers', keywords: ['grok'] },

  { id: 'models-status', section: 'models', label: 'What runs your dictation', description: 'Pick this computer or a cloud service, and see what is wrong', target: 'models-status', keywords: ['provider', 'service', 'engine', 'cost', 'price', 'free', 'not working', 'does not work', 'stopped working', 'broken', 'fails', 'error', 'whisper'], formerly: ['Models', 'Providers'] },
  { id: 'models-presets', section: 'models', label: 'Run on this device', description: 'Free and private models that work without internet', target: 'model-presets', keywords: ['recommended', 'local', 'offline', 'on device', 'download', 'private', 'computer'], formerly: ['Model presets', 'Local AI'] },
  { id: 'models-speed', section: 'models', label: 'Fastest, Balanced or Quality', description: 'Trade speed for accuracy in the service you use', target: 'models-active', fallbackTarget: 'models-status', keywords: ['speed', 'slow', 'accurate', 'recommended', 'cloud'], formerly: ['Cloud setups', 'Model selection'] },
  { id: 'models-backups', section: 'models', label: 'Backup', description: 'What takes over when your service does not answer', target: 'models-backups', fallbackTarget: 'advanced-models', keywords: ['outage', 'down', 'second', 'chain'], formerly: ['Fallback', 'Fallback models'] },
  { id: 'models-offline', section: 'models', label: 'Keep working offline', description: 'A model on this device takes over without internet', target: 'models-offline', fallbackTarget: 'model-presets', keywords: ['internet', 'network', 'airplane'], formerly: ['Offline fallback'] },
  { id: 'models-automatic', section: 'models', label: 'Pick the fastest service', description: 'Try whichever connected service has been quickest', target: 'models-automatic', fallbackTarget: 'models-status', keywords: ['speed', 'automatic', 'order'] },
  { id: 'models-advanced', section: 'models', label: 'More options', description: 'Exact models, backup order, cleanup prompt and memory', target: 'advanced-models', keywords: ['custom', 'expert', 'power user', 'fine tune'], formerly: ['Advanced models'] },
  { id: 'models-transcription', section: 'models', label: 'Speech model', description: 'Choose the exact model that turns speech into text', target: 'models-transcription', fallbackTarget: 'advanced-models', keywords: ['speech to text', 'stt', 'voice'], formerly: ['Transcription models'] },
  { id: 'models-cleanup', section: 'models', label: 'Cleanup model', description: 'Choose the exact model that tidies the text', target: 'models-cleanup', fallbackTarget: 'advanced-models', keywords: ['llm', 'rewrite', 'clean up'], formerly: ['Cleanup models'] },
  { id: 'models-prompt', section: 'models', label: 'Cleanup prompt', description: 'Edit the instructions the cleanup model follows', target: 'models-cleanup', fallbackTarget: 'advanced-models', keywords: ['instructions', 'llm', 'rewrite', 'edit'], formerly: ['Edit cleanup prompt'] },
  { id: 'models-strategy', section: 'models', label: 'Compare two speech models', description: 'Check one model against another before cleanup', target: 'models-strategy', fallbackTarget: 'advanced-models', keywords: ['single model', 'dual model', 'accuracy'], formerly: ['Transcription strategy'] },
  { id: 'models-memory', section: 'models', label: 'Free up memory', description: 'When models on this device are unloaded', target: 'models-memory', fallbackTarget: 'advanced-models', keywords: ['ram', 'vram', 'unload', 'local'], formerly: ['Memory policy', 'Local model memory policy'] },
  { id: 'models-folder', section: 'models', label: 'Downloaded models', description: 'Open the folder that holds them', target: 'models-folder', fallbackTarget: 'advanced-models', keywords: ['files', 'downloads', 'storage', 'disk'], formerly: ['Models folder', 'Open models folder'], desktopOnly: true },

  { id: 'privacy-agent-access', section: 'privacy', label: 'Connected agents and apps', description: 'Take back access from every agent and app at once', target: 'privacy-agent-access', keywords: ['revoke', 'agent access', 'permission', 'ai', 'claude', 'codex', 'disconnect'], desktopOnly: true },
  { id: 'privacy-analytics', section: 'privacy', label: 'Share usage analytics', description: 'Send feature usage under a random ID to help improve Verenu', target: 'privacy-analytics', keywords: ['telemetry', 'posthog', 'tracking', 'opt out', 'data collection'], formerly: ['Share pseudonymous product analytics', 'Product analytics'] },
  { id: 'privacy-service-checks', section: 'privacy', label: 'Outage and service checks', description: 'Control background provider and service health requests', target: 'privacy-service-checks', keywords: ['network', 'status', 'api.verenu.com', 'provider down', 'messages'], formerly: ['Allow Verenu service checks', 'Verenu service checks'] },
  { id: 'privacy-model-details', section: 'privacy', label: 'Model details from models.dev', description: 'Label models using a public catalog', target: 'privacy-model-details', keywords: ['network', 'catalog', 'models dev'] },
  { id: 'privacy-local-downloads', section: 'privacy', label: 'Local model downloads', description: 'Allow or block downloads of on-device models', target: 'privacy-local-downloads', keywords: ['hugging face', 'network', 'block download', 'offline'] },
  { id: 'privacy-terms', section: 'privacy', label: 'Terms and privacy', description: 'See or accept the terms', target: 'privacy-consent-status', keywords: ['consent', 'legal', 'accept', 'agreement'], formerly: ['Terms and Privacy Policy'] },
  { id: 'privacy-install-id', section: 'privacy', label: 'Install ID', description: 'Copy the random ID of this installation for support', target: 'privacy-install-id', keywords: ['support', 'identifier'] },
  { id: 'privacy-delete-data', section: 'privacy', label: 'Delete my data', description: 'Erase history, settings, words, and keys', target: 'privacy-delete-data', keywords: ['erase', 'reset', 'wipe', 'remove everything', 'gdpr'] },
  { id: 'text-learning', section: 'text', label: 'Auto-learn corrections', description: 'Remember words after you correct them', target: 'text-learning', keywords: ['dictionary', 'corrections', 'auto learn', 'on-device learning', 'activity', 'names', 'misheard'] },
  { id: 'text-expiration', section: 'text', label: 'Delete unused words', description: 'Remove words you have not said for a while, and restore them', target: 'text-vocabulary-expiration', keywords: ['expire', 'cleanup words', 'dictionary', 'restore', 'deleted vocabulary', 'review'], formerly: ['Delete unused vocabulary', 'Vocabulary expiration'] },
  { id: 'style-cleanup', section: 'style', label: 'Cleanup', description: 'Choose how much Verenu tidies what you say', target: 'style-cleanup', keywords: ['style', 'light', 'medium', 'high', 'intensity', 'rewrite', 'prompt'], formerly: ['Cleanup level'], desktopOnly: true },
  { id: 'style-tone', section: 'style', label: 'Tone', description: 'Choose how your text reads', target: 'style-tone', keywords: ['style', 'casual', 'formal', 'friendly', 'professional', 'voice'], desktopOnly: true },
  { id: 'privacy-history', section: 'privacy', label: 'Transcription history', description: 'Choose how long past dictations are kept', target: 'privacy-history', keywords: ['retention', 'delete history', 'clear history', 'storage', 'recordings', 'old dictations'] },
  { id: 'privacy-cache', section: 'privacy', label: 'Cleanup cache', description: 'Turn caching of cleaned text on or off, and clear stored results', target: 'privacy-cache', keywords: ['storage', 'clear'] },
  { id: 'privacy-export', section: 'privacy', label: 'Export backup', description: 'Save a backup of Verenu data', target: 'privacy-backup', keywords: ['backup', 'download', 'data', 'move to new computer'] },
  { id: 'privacy-import', section: 'privacy', label: 'Import backup', description: 'Restore Verenu data from a backup', target: 'privacy-backup', keywords: ['backup', 'restore', 'data'] },

  { id: 'audio-microphone', section: 'advanced', label: 'Input device', description: 'Choose the microphone and how it is processed', target: 'audio-microphone', keywords: ['mic', 'input', 'headset', 'device'], formerly: ['Microphone', 'Audio'] },
  { id: 'audio-gain', section: 'advanced', label: 'Microphone gain', description: 'Make quiet speech louder', target: 'audio-gain', keywords: ['mic', 'volume', 'input', 'clipping', 'quiet', 'too quiet', 'sensitivity'] },
  { id: 'audio-system-mute', section: 'advanced', label: 'Music and other sound', description: 'Keep it playing, pause it, turn it down or mute it while you dictate', target: 'audio-system-mute', keywords: ['music', 'speaker', 'volume', 'ducking', 'duck', 'fade', 'turn down', 'stop muting', 'keep playing', 'computer audio', 'media', 'spotify', 'youtube', 'videos', 'mpris', 'playback', 'stop music'], formerly: ['Mute other sound', 'Mute system audio', 'Mute PC audio', 'Mute device audio', 'Pause music and videos', 'Pause media while dictating', 'Volume of audio while dictating', 'Advanced volume fades'] },
  ...(isMac ? [{ id: 'audio-exclusive', section: 'advanced' as const, label: 'Exclusive microphone access', description: 'Stop other apps from hearing you while you dictate', target: 'audio-exclusive', keywords: ['mic', 'input', 'other apps', 'reserve'] }] : []),
  { id: 'sub-apps-shortcut', section: 'subapps', label: 'Sub-app capture shortcut', description: 'Change the shortcut that saves the focused window as a sub-app', target: 'sub-apps-shortcut', keywords: ['sub-app', 'subapp', 'capture', 'shortcut', 'hotkey', 'window', 'discord', 'slack'] },
  ...(isWindows || (isLinux && !isAndroid) ? [{ id: 'audio-mic-mute-button', section: 'advanced' as const, label: "Dictate with the mic's mute button", description: 'Mute then unmute the mic to toggle hands-free dictation', target: 'audio-mic-mute-button', keywords: ['pipewire', 'mute', 'microphone', 'handsfree', 'headset button'], formerly: ['Use microphone mute button for dictation'] }] : []),
  { id: 'audio-noise', section: 'advanced', label: 'Noise reduction', description: 'Remove background noise before transcription', target: 'audio-noise', keywords: ['rnnoise', 'background', 'mic', 'fan', 'static'] },
  ...(isLinux && !isAndroid ? [{ id: 'audio-echo', section: 'advanced' as const, label: 'Echo cancellation', description: 'Stop speakers being picked up by the microphone', target: 'audio-echo-cancellation', keywords: ['aec', 'speakers', 'pipewire', 'feedback'] }] : []),
  { id: 'audio-nvidia', section: 'advanced', label: 'NVIDIA noise removal (RE-USE)', description: 'Stronger noise removal on an NVIDIA graphics card', target: 'audio-nvidia-reuse', keywords: ['gpu', 'reuse', 'rtx', 'real-time', 'experimental'], formerly: ['NVIDIA RE-USE'], fallbackTarget: 'audio-noise', desktopOnly: true },
  { id: 'audio-sounds', section: 'advanced', label: 'Sound effects volume', description: 'Set the volume of dictation chimes', target: 'audio-sounds', keywords: ['chime', 'sound', 'mute', 'beep', 'ding', 'start sound'] },

  { id: 'sync-this-device', section: 'sync', label: 'This device', description: 'Rename this device and manage its sync identity', target: 'sync-this-device', keywords: ['device name', 'lan'] },
  { id: 'sync-paired', section: 'sync', label: 'Your devices', description: 'View, sync, or remove paired devices', target: 'sync-paired', keywords: ['lan', 'remove', 'sync now'], formerly: ['Paired devices'] },
  { id: 'sync-nearby', section: 'sync', label: 'Nearby devices', description: 'Find and pair another Verenu device', target: 'sync-nearby', keywords: ['lan', 'pair', 'network'] },
  { id: 'sync-link', section: 'sync', label: 'Link through another device', description: 'Link two devices that both know a third one', target: 'sync-nearby', keywords: ['pair', 'introduce', 'without code'] },
  { id: 'sync-muting', section: 'sync', label: 'Silence my other devices while I dictate', description: 'Pause or mute paired devices during dictation', target: 'sync-muting', keywords: ['mute', 'mute my other devices', 'mute paired devices', 'pause', 'quiet', 'dictation', 'audio', 'tailscale', 'lan'], formerly: ['Synchronous muting', 'Mute my other devices while I dictate'] },
  { id: 'sync-mute-allowed', section: 'sync', label: 'Let my other devices silence this one', description: 'Pause or mute this device while you dictate on another', target: 'sync-mute-allowed', keywords: ['mute', 'pause', 'quiet', 'allow', 'permission', 'be muted', 'mute this device', 'audio', 'sound', 'remote', 'synchronous muting'], formerly: ['Let my other devices mute this one'] },
  ...(isMac ? [] : [{ id: 'sync-pause-media', section: 'sync' as const, label: 'When silenced', description: 'Pause music and videos here while you dictate on another device, or only mute them', target: 'sync-pause-media', keywords: ['pause', 'resume', 'media', 'music', 'video', 'only mute', 'player', 'other devices'] }]),

  { id: 'about-version', section: 'about', label: 'Version', description: 'View the installed Verenu version', target: 'about-version', keywords: ['release', 'build', 'developer mode'] },
  { id: 'about-license', section: 'about', label: 'License', description: 'View the Verenu software license', target: 'about-license', keywords: ['mit', 'open source'] },
  ...(feedbackAvailable
    ? [{ id: 'about-feedback', section: 'about' as const, label: 'Feedback', description: 'Report a problem in a short browser form', target: 'about-feedback', keywords: ['bug', 'broken', 'issue', 'help', 'support', 'contact'] }]
    : []),
  { id: 'about-website', section: 'about', label: 'Website', description: 'Open the Verenu website', target: 'about-website', keywords: ['link'] },
  { id: 'about-source', section: 'about', label: 'Source', description: 'Open the Verenu source code', target: 'about-source', keywords: ['github', 'repository'] },
  { id: 'about-setup', section: 'about', label: 'Setup', description: 'Run onboarding again', target: 'about-setup', keywords: ['onboarding', 'provider', 'defaults'] },
  { id: 'about-updates', section: 'about', label: 'Updates', description: 'Check for a newer Verenu release', target: 'about-updates', keywords: ['upgrade', 'release'] },
  { id: 'about-beta', section: 'about', label: 'Beta updates', description: 'Receive early prerelease builds from master', target: 'about-beta', keywords: ['preview', 'development'] },

  { id: 'permissions-macos', section: 'permissions', label: isAndroid ? 'Permissions' : 'macOS permissions', description: isAndroid ? 'Let Verenu hear you, type for you and show its button' : 'Manage microphone, accessibility, and Keychain access', target: 'permissions', keywords: ['microphone', 'accessibility', 'keychain'] },
  { id: 'apps-mappings', section: 'apps', label: 'App mappings', description: 'Configure per-app cleanup and tone overrides', target: 'apps-mappings', keywords: ['applications', 'tone', 'legacy'] },

  { id: 'sync-devices', section: 'sync', label: 'LAN device sync', description: 'Pair nearby devices and configure device sync', target: 'sync-paired', keywords: ['network', 'pairing'] },
  { id: 'developer-setup', section: 'developer', label: 'Force setup on launch', description: 'Show onboarding every time Verenu starts', target: 'developer-setup', keywords: ['onboarding', 'startup'] },
  ...(hasNativePill ? [{ id: 'developer-web-pill', section: 'developer' as const, label: 'Web pill', description: 'Show the dictation pill as a web page, like before', target: 'developer-web-pill', keywords: ['pill', 'native', 'memory', 'ram', 'fallback'] }] : []),
  { id: 'developer-ruin-accessibility', section: 'developer', label: 'Ruin accessibility', description: 'Dump diagnostics into the accessibility tree for agent SnapShots', target: 'developer-ruin-accessibility', keywords: ['a11y', 'snapshot', 'debug', 'agent', 't3'] },
  { id: 'developer-logs', section: 'developer', label: 'Real-time logs', description: 'View the current diagnostic log stream', target: 'developer-log-stream', keywords: ['debug', 'log stream'] },
  { id: 'developer-verbose', section: 'developer', label: 'Verbose logging', description: 'Write more detail to the logs. It can include dictated text', target: 'developer-logs', keywords: ['debug', 'logging', 'logs'] },
  { id: 'developer-dictation-archive', section: 'developer', label: 'Dictation archive', description: 'Keep a full local record of every dictation', target: 'developer-dictation-archive', keywords: ['log', 'record', 'benchmark', 'audio', 'export', 'prompt'] },
  { id: 'developer-benchmark', section: 'developer', label: 'Cleanup benchmark', description: 'Label dictations for testing cleanup prompts', target: 'developer-benchmark', keywords: ['prompt', 'flag', 'bad', 'cases', 'test'] },
  { id: 'developer-download-logs', section: 'developer', label: 'Download logs', description: 'Save session logs to the Downloads folder', target: 'developer-download-logs', keywords: ['debug', 'export'] },
  { id: 'developer-status', section: 'developer', label: 'Provider status check', description: 'Fetch and inspect the provider status response', target: 'developer-status', keywords: ['api', 'health'] },
  { id: 'developer-simulations', section: 'developer', label: 'UI simulations', description: 'Preview outage and offline notices', target: 'developer-simulations', keywords: ['test', 'notice'] },
  { id: 'developer-notifications', section: 'developer', label: 'System notification test', description: 'Send and test a native notification', target: 'developer-notifications', keywords: ['toast', 'test'] },
  { id: 'developer-notifications-sync', section: 'developer', label: 'Large sync notification test', description: 'Send and test the notification for a large sync', target: 'developer-notifications-sync', keywords: ['toast', 'test', 'catch up'] },
  { id: 'developer-installer', section: 'developer', label: 'Installer test', description: 'Test the installer update flow', target: 'developer-installer', keywords: ['update', 'release'] },
];

/** What Models & providers calls these on the desktop. The phone's page keeps the names above. */
const DESKTOP_MODELS_PAGE: Record<string, Partial<SettingsSearchEntry>> = isAndroid ? {} : {
  'custom-providers': { label: 'Add provider', description: 'Ollama, LM Studio, Anthropic, or any compatible address' },
  'api-keys': { description: 'Connect a provider, or replace or remove its key' },
  'models-status': { label: 'Your providers', description: 'See what turns your voice into text, what tidies it, and what is wrong' },
  'models-presets': { label: 'This computer' },
  'models-speed': { label: 'Priority', description: 'Choose between price and accuracy' },
  'models-backups': { description: 'What takes over when a provider does not answer' },
  'models-offline': { label: 'Offline backup', description: 'A model on this computer takes over without internet' },
  'models-automatic': { label: 'Use the fastest provider', description: 'Start with whichever provider has been quickest' },
  'models-advanced': { label: 'Advanced options', description: 'Exact models, backups, cleanup prompt and memory' },
  'models-prompt': { target: 'models-prompt' },
  'models-memory': { description: 'When models on this computer are unloaded' },
  'models-folder': { description: 'See, delete, or find the files of models on this computer' },
};
const named = (entry: SettingsSearchEntry): SettingsSearchEntry => {
  const names = DESKTOP_MODELS_PAGE[entry.id];
  return names ? { ...entry, ...names, formerly: names.label ? [entry.label, ...(entry.formerly ?? [])] : entry.formerly } : entry;
};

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
  { id: 'general-pill-position', section: 'general', label: 'Pill position', description: "Choose where the dictation pill sits: on the keyboard's mic button, next to the text field, or where you drop it", target: 'general-pill-position', keywords: ['pill', 'overlay', 'button', 'keyboard', 'top', 'left', 'right', 'camera', 'punch hole', 'drag', 'move', 'free', 'text field', 'cover', 'gboard', 'voice typing', 'dictation key', 'microphone'], androidOnly: true },
  { id: 'general-pill-dock-position', section: 'general', label: 'Pill position without a keyboard', description: 'Choose where the dictation pill waits when no keyboard is open', target: 'general-pill-dock-position', keywords: ['pill', 'overlay', 'button', 'hidden keyboard', 'dock'], androidOnly: true },
];

export const SETTINGS_SEARCH_ENTRIES: readonly SettingsSearchEntry[] = [
  ...BASE_ENTRIES.map(named),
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

/** Words people type in a question that say nothing about which setting they want. */
const FILLER_WORDS = new Set(('a an and are at be by can cant change choose do does dont for from get how i in is it its '
  + 'make me my of off on or set should so stop switch that the this to turn use want what when where which while why with you your').split(' '));

/** "muting", "muted" and "mute" should all find the same setting. */
function stem(word: string): string {
  const base = word.length > 5 ? word.replace(/(ing|ed|es)$/, '') : word;
  return base.length > 3 ? base.replace(/[es]$/, '') : base;
}

/** Each service's key is its own result only when someone names the service. Otherwise "API keys" stands for all. */
const namesService = (entry: SettingsSearchEntry, tokens: string[]) => {
  const words = normalize([entry.label.replace('API key', ''), ...(entry.keywords ?? [])].join(' ')).split(' ');
  return tokens.some((token) => words.some((word) => word.startsWith(token)));
};

function scoreEntry(entry: SettingsSearchEntry, query: string, tokens: string[], partial: boolean): number {
  if (entry.id.startsWith('keys-') && !namesService(entry, tokens)) return -1;
  const names = [entry.label, ...(entry.formerly ?? [])].map(normalize);
  const description = normalize(entry.description);
  const keywords = normalize(entry.keywords?.join(' ') ?? '');
  const haystack = `${names.join(' ')} ${description} ${keywords}`;
  const words = haystack.split(' ');
  // Only the start of a word counts, so "gain" does not find "again".
  const found = tokens.filter((token) => words.some((word) => word.startsWith(stem(token))));
  if (partial ? found.length === 0 : found.length < tokens.length) return -1;

  if (names[0] === query) return 120;
  if (names.includes(query)) return 110;
  if (names.some((name) => name.startsWith(query))) return 100;
  if (names.some((name) => ` ${name}`.includes(` ${query}`))) return 80;
  if (` ${keywords}`.includes(` ${query}`)) return 55;
  const inName = tokens.filter((token) => names.some((name) => name.includes(stem(token)))).length;
  return (partial ? 35 * (found.length / tokens.length) : 35) + inName;
}

export function searchSettings(
  rawQuery: string,
  visibleSections: readonly SettingsSectionId[],
  limit = 24,
  android = isAndroid,
): SettingsSearchEntry[] {
  const query = normalize(rawQuery);
  if (!query) return [];
  const all = query.split(' ');
  const useful = all.filter((token) => !FILLER_WORDS.has(token));
  const visible = new Set(visibleSections);
  const candidates = SETTINGS_SEARCH_ENTRIES
    .filter((entry) => visible.has(entry.section) && (android ? !entry.desktopOnly : !entry.androidOnly) && (entry.offered?.() ?? true));

  const rank = (tokens: string[], partial: boolean, atLeast = 0) => candidates
    .map((entry) => ({ entry, score: scoreEntry(entry, tokens.join(' '), tokens, partial) }))
    .filter((result) => result.score >= atLeast)
    .sort((a, b) => b.score - a.score
      // "Gemini" means the service before any one of its models.
      || Number(a.entry.id.startsWith('model-')) - Number(b.entry.id.startsWith('model-'))
      || a.entry.label.localeCompare(b.entry.label))
    .slice(0, limit)
    .map((result) => result.entry);

  const exact = rank(all, false);
  if (!useful.length || (exact.length && useful.length === all.length)) return exact;
  // "turn off cleanup" is about cleanup. A setting named or tagged with the whole phrase still comes first.
  const loose = [...new Set([...rank(all, false, 55), ...rank(useful, false), ...exact])].slice(0, limit);
  if (loose.length >= 3 || useful.length < 2) return loose;
  // A whole sentence rarely matches every word. Add the settings that match the most of it.
  return [...new Set([...loose, ...rank(useful, true)])].slice(0, 6);
}

/** What to mark in a result: the start of each word that was typed, and its stem when only that matches. */
export function searchStarts(rawQuery: string): string[] {
  const all = normalize(rawQuery).split(' ').filter(Boolean);
  const useful = all.filter((token) => !FILLER_WORDS.has(token));
  return [...new Set((useful.length ? useful : all).flatMap((token) => [token, stem(token)]))];
}

/** Why a setting is in the list, when its own name does not say. */
export function searchReason(entry: SettingsSearchEntry, starts: readonly string[]): string {
  const names = (value: string) => normalize(value).split(' ').some((word) => starts.some((start) => word.startsWith(start)));
  if (names(entry.label)) return '';
  const former = entry.formerly?.find(names);
  return former ? `Was called ${former}` : entry.description;
}
