<div align="center">
  <img src="docs/banner.svg" alt="Verenu" width="800"/>
</div>

<p align="center">
  Free, open-source AI dictation for Windows, macOS, and Linux. Hold a hotkey, talk, release, and cleaned-up text is typed into any app.
  <br/>
  <em>Local-first. BYOK or local models. Optional product analytics, off whenever you want. A free, open-source alternative to closed-source dictation Wispr Flow.</em>
</p>

<p align="center">
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-2b2422"></a>
  <a href="docs/DATA_AND_PRIVACY.md"><img alt="Privacy: local-first" src="https://img.shields.io/badge/privacy-local--first-c44632"></a>
  <a href=".github/workflows/pr-checks.yml"><img alt="PR checks" src="https://img.shields.io/badge/checks-PR%20workflow-5b554a"></a>
</p>

## What Verenu Is

Verenu is a free, open source desktop AI dictation app for Windows, macOS, and Linux, built with Tauri, Svelte, Rust, and SQLite.

It records locally, sends audio and text only to the AI providers you choose, keeps your app data on your machine, and avoids the usual Electron bloat. The goal is simple: fast dictation, predictable formatting, and privacy that is easy to understand.

This README describes `master`. The latest release is [0.21.0 beta](https://github.com/Verenu/Verenu/releases/tag/v0.21.0), which does not yet include everything here: agent control, triage, the terms prompt, the Appearance settings page, and the newest cleanup models are still unreleased.

## What It Does

- Hold-to-record dictation with global hotkeys, plus a handsfree toggle mode
- Contexts: group apps and websites with the tone, cleanup rules, custom instructions, vocabulary, and snippets that belong there
- Provider choice for transcription and cleanup, including custom endpoints and fully local transcription and cleanup
- Local history, insights, local settings, and local data export/import
- Optional auto-learn from repeated manual corrections
- [Sync between paired devices](docs/lan-sync.md) over your local network or Tailscale

Contexts are the main place to configure app-specific behavior. They connect apps and websites to cleanup, tone, custom instructions, vocabulary, and snippets. The old standalone pages remain available only as legacy compatibility pages.

For more details: [Contexts](docs/CONTEXTS.md), [Vocabulary](docs/VOCABULARY.md), [Snippets](docs/SNIPPETS.md), [Cleanup Levels](docs/CLEANUP_LEVELS.md), [Custom Providers](docs/CUSTOM_PROVIDERS.md), and [Local Transcription](docs/LOCAL_TRANSCRIPTION.md).

Appearance can follow the operating system, stay in light or dark mode, or use a built-in or custom theme. The default surfaces are neutral near-white and charcoal, and the accent can be changed independently to any six-digit hex color. See [Appearance and settings](docs/APPEARANCE.md).

Agents and scripts can opt into validated native settings/Context control and
private historical diagnostics. See [Agent control](docs/AGENT_CONTROL.md) for
access, retention limits and the optional harness skill installer.

## Platform Support

Verenu supports Windows, macOS, and Linux (with Omarchy Quattro/Hyprland as the primary Linux environment). An [Android version](docs/ANDROID.md) is in beta and ships only with [nightly releases](https://github.com/Verenu/Verenu/releases), as an APK for ARM64 phones.

### Windows

- Windows 10 and 11
- Uses WebView2, not Electron
- Default hold-to-record hotkey: <kbd>Ctrl</kbd> + <kbd>Windows</kbd>
- API keys are stored in Windows Credential Manager

### macOS

- Apple Silicon and Intel builds are supported
- On Intel Macs, local options are limited to Apple Speech and Whisper transcription; local cleanup models are not available
- Default hold-to-record hotkey: <kbd>Option</kbd> + <kbd>Space</kbd>
- API keys are stored in Keychain
- Verenu needs macOS permissions for real-world use:
  - Microphone, to capture audio
  - Accessibility, to inject text and interact with focused apps
  - Notifications are optional and only affect status and update alerts

macOS support is not an afterthought anymore. It is part of the normal app flow, and the repo includes macOS-specific hotkey, permissions, injection, updater, and key-storage logic.

### Linux (Wayland)

- Arch Linux with Omarchy Quattro and Hyprland is the primary supported setup
- Default hold-to-record hotkey: <kbd>Ctrl</kbd> + <kbd>Super</kbd>
- Global shortcuts use the XDG Desktop Portal; API keys use Freedesktop Secret Service
- Native Wayland clipboard/focus integration is used for paste and clipboard restoration

For more details: [Install Verenu](docs/INSTALL.md), [Troubleshooting](docs/TROUBLESHOOTING.md), and [macOS code signing](docs/macos-code-signing.md).

## How It Works

1. Verenu records audio locally while you hold the hotkey.
2. When you release, it either transcribes locally or sends the audio to your chosen cloud transcription provider.
3. If cleanup is enabled, it sends the resulting raw text to your chosen cleanup model so filler words, punctuation, tone, context instructions, and formatting rules can be applied.
4. It pastes the final text back into the app that had focus when you started.
5. It stores local history and optional learning data on your machine.

For more details: [Your First Dictation](docs/FIRST_DICTATION.md) and [Architecture](docs/ARCHITECTURE.md).

## Data And Privacy

For experimental agent-assisted troubleshooting, run `node packages/verenu-cli/bin/verenu.js triage` from a source checkout. See [Verenu triage](packages/verenu-cli/README.md).

Verenu's own server (`api.verenu.com`) serves public app metadata such as provider status and notices, and records your acceptance of the terms. Your dictated audio and text either stay on your device or go directly to the providers you choose; they never touch a Verenu server.

### Stays on your device

- API keys in Windows Credential Manager, macOS Keychain, or Freedesktop Secret Service on Linux
- Settings in local app storage
- Transcription history in local SQLite
- Context groups, app and website targets, vocabulary, snippets, and auto-learn data in local SQLite
- Update-dismiss state, model preferences, and context group targets
- Local session logs retained for up to 30 days within a 256 MiB budget, with
  low-disk pauses. [Locations and agent diagnosis](docs/TROUBLESHOOTING.md#session-logs-for-agents)

### Leaves your device

- Local transcription plus local cleanup, or Cleanup Off, keeps audio and transcript on device after the model download
- Local transcription plus cloud cleanup keeps audio on device but sends transcript text to the cleanup provider
- Cloud transcription sends recorded audio to your chosen transcription provider
- Context instructions, cleanup settings, and selected model metadata go with cleanup requests
- Update checks read the public release feed and checksums on github.com
- Accepting the terms sends a random install ID, the accepted versions, and the time to `api.verenu.com`
- Optional GitHub Insights sends a username and date range to GitHub's public contribution calendar. If the profile owner enables **Show private contributions**, GitHub may include anonymized private counts. Verenu does not send dictated text or sign in to GitHub for this feature; public commit search is used only when the calendar cannot be read.
- Provider status, health, and terms version checks hit `api.verenu.com` (public status only, no dictated content, keys, or history). You can disable these background checks in Settings → Privacy.
- The feedback buttons open a PostHog form in your browser with your app version and operating system in the link. Nothing else is added.

### Optional product analytics

Supported builds may use PostHog for privacy-preserving product analytics. Analytics turns on when you accept the terms so we can understand coarse feature usage, settings adoption, and reliability, but you can turn it off during onboarding or at any time in **Settings → Privacy**. In 0.21.0 beta, which has no terms prompt, analytics is on by default.

Analytics uses random installation, session, and dictation identifiers. The
installation ID persists across launches until opt-out; it is not derived from
an account or device identifier. Analytics excludes dictated audio, transcripts,
cleaned text, prompts, clipboard contents, window or app contents, URLs,
accessibility text, credentials, microphone names, and raw error messages. See
the [analytics contract](docs/ANALYTICS.md) and [privacy breakdown](docs/DATA_AND_PRIVACY.md).

Read the full breakdown in [docs/DATA_AND_PRIVACY.md](docs/DATA_AND_PRIVACY.md).

## AI Providers

You choose the providers. Verenu does not lock you into one stack.

| Provider | Default transcription model | Default cleanup model |
| --- | --- | --- |
| Local | `parakeet-v3` | `qwen2.5-3b-instruct` |
| Apple Intelligence | not available | On-device, eligible Macs on macOS 26 or newer |
| Groq | `whisper-large-v3-turbo` | `qwen/qwen3.8-27b` |
| OpenAI | `gpt-transcribe` | `gpt-6-luna` |
| Google | `gemini-3.5-transcribe` | `gemini-3.5-flash-lite` |
| AssemblyAI | `universal-3-6-pro` | not available |
| OpenRouter | `openai/whisper-large-v3` | `openai/gpt-6-luna` |
| xAI | `grok-voice-transcribe-2.0` | `grok-4.3` |

In 0.21.0 beta, the cleanup defaults are `gpt-4o-mini` for OpenAI, `openai/gpt-4o-mini` for OpenRouter, and `grok-4-fast-non-reasoning` for xAI. The OpenAI transcription default is `gpt-4o-transcribe`.

Setup offers Groq (recommended), Google Gemini, OpenAI, and On this device. Add AssemblyAI, OpenRouter, xAI, or a [custom endpoint](docs/CUSTOM_PROVIDERS.md) later in **Settings → Models & providers**. That page picks a speech and a cleanup model from all the providers you add and uses the others as backups. **Priority** says whether price or accuracy matters more, and **Advanced options** lets you pick exact models and backups. On a phone, each service offers Fastest, Balanced, and Quality instead. [Model lists refresh](docs/MODEL_DISCOVERY.md) from most providers, and you can enter other model IDs yourself. See [API keys](docs/API_KEYS.md).

If you care about privacy, speed, retention, or cost, judge the provider on its own policy. Once data leaves Verenu and hits a provider API, that provider's rules apply. Local transcription with cloud cleanup is still not fully local because the transcript text leaves the device.

### Enhanced transcription

**Advanced options** includes **Compare two speech models**. On a phone it is under **More options**, and Quality turns it on. It runs the primary model and the first configured transcription fallback (together for cloud models, one at a time for local ones), then sends two successful candidates to the cleanup model for reconciliation. If a candidate fails, later fallbacks are tried until two models work or the chain is exhausted. This can improve word choices when providers disagree, but it uses another transcription request and may add latency.

For more details: [Add Your API Key](docs/API_KEYS.md) and [Privacy & Data](docs/PRIVACY_SUMMARY.md).

## Setup

### Prerequisites

- Node.js 24 LTS, matching CI
- Rust and Cargo
- CMake and libclang, to build the bundled whisper.cpp
- Python 3.8+ (required by `npm test`; the OnePyFone test runner is a Python script)
- Windows: WebView2
- macOS: Xcode Command Line Tools are recommended for local builds
- Linux: development packages for WebKitGTK 4.1, Ayatana AppIndicator, librsvg, ALSA, libxdo, and OpenSSL

To install a release build instead, see [Install Verenu](docs/INSTALL.md).

### Run in development

```bash
git clone https://github.com/Verenu/Verenu.git
cd Verenu
npm install
npm run tauri dev
```

### Useful commands

```bash
npm test
npm run check
npm run lint
npm run test:rust
npm run test:live
npm run test:native
```

For more details: [Install Verenu](docs/INSTALL.md), [Contributing](docs/CONTRIBUTING.md), and [Testing](docs/TESTING.md).

## Release Flow

`master` is the only shared integration and release branch.

The normal flow is:

1. Create a short-lived feature or fix branch from `master`.
2. Open a pull request directly into `master`.
3. Let the required CI checks run, review the change, and merge it into `master`.
4. The morning nightly workflow reads `master`; run the manual installer
   workflow from `master` when a production build is needed.

If you are contributing, read [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md) before you start.

For more details: [Release Process](docs/RELEASE.md), [Changelog](docs/CHANGELOG.md), and [Contributing](docs/CONTRIBUTING.md).

## Why Tauri

- No bundled Chromium
- Lower idle RAM
- Native OS integrations where they actually matter
- Better fit for a background dictation tool than a browser-shaped desktop app

For more details: [Architecture](docs/ARCHITECTURE.md).

## Contact

- Website: [verenu.com](https://verenu.com)
- General inquiries: [hello@verenu.com](mailto:hello@verenu.com)
- Support: [docs/SUPPORT.md](docs/SUPPORT.md) or [support@verenu.com](mailto:support@verenu.com)
- Security: [docs/SECURITY.md](docs/SECURITY.md) or [security@verenu.com](mailto:security@verenu.com)

## License

MIT. See [LICENSE](LICENSE).
