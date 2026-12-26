# Contributing to Verenu

Verenu is a Tauri desktop app for Windows, macOS, and Linux. Keep changes focused, lightweight, privacy-aware, and grounded in how the app actually works.

## Branch Flow

`master` is the only shared integration and release branch. All changes go
through a pull request directly into `master`; there is no separate `dev`
integration branch.

The default workflow is:

1. Create a short-lived feature or fix branch from `master`.
2. Make the change and run the smallest useful local checks.
3. Open a pull request targeting `master`.
4. Address review feedback and CI failures, then merge once the checks pass.

Direct pushes to `master` should be reserved for repository administration or
urgent recovery. Normal project work belongs in a PR, including work that
changes release flow, privacy boundaries, provider behavior, core dictation
behavior, or updater behavior.

## Pull Requests

Normal changes use one pull request directly into `master`.

- Start the branch from `master`.
- Set the pull request base to `master`.
- Wait for PR Checks and Dependency Review to pass.
- Address review feedback and CI failures before merging.
- Do not open an intermediate pull request into `dev`.

Use the worktree assigned to your thread. Verify its branch and changes before creating a pull request:

```powershell
git branch --show-current
git diff --stat
```

The branch should belong to this task and the PR base should be `master`.
Before committing, review exactly what is staged:

```powershell
git diff --cached
```

## Before You Start

- Read [`../AGENTS.md`](../AGENTS.md) for repo architecture, platform gotchas, and testing notes.
- Read [ARCHITECTURE.md](ARCHITECTURE.md) for the public architecture map.
- Read [TESTING.md](TESTING.md) for the full test matrix.
- Check [ROADMAP.md](ROADMAP.md) for current bugs and long-term context.
- Do not treat roadmap ideas as approved scope by default.
- Do not commit personal information, API keys, clipboard contents, local secrets, or screenshots with private text.
- If you change data flow or retention behavior, update [DATA_AND_PRIVACY.md](DATA_AND_PRIVACY.md).

## Setup

### Prerequisites

- Node.js 24 LTS, matching CI
- Rust and Cargo
- CMake and libclang, to build the bundled whisper.cpp
- Linux: development packages for WebKitGTK 4.1, Ayatana AppIndicator, librsvg, ALSA, libxdo, and OpenSSL
- Python 3.8+ (required by `npm test` because the OnePyFone test runner is a Python script)
- Windows: WebView2
- macOS: Xcode Command Line Tools are recommended

### Install dependencies

```bash
npm install
```

### Run the app

```bash
npm run tauri dev
```

### Browser development

`npm run dev` starts a frontend-only preview with local browser mocks. It does
not exercise persistence, providers, or native integration. For application
verification, start an isolated real Rust-backed session:

```bash
npm run dev:session -- --synthetic-seed
```

Open the private access link printed by the launcher. See
[Browser dev sessions](DEV_SESSIONS.md) for prerequisites and ownership rules.

## Platform Notes

### Windows

- Default hold-to-record hotkey is <kbd>Ctrl</kbd> + <kbd>Windows</kbd>.
- API keys live in Windows Credential Manager.
- Verenu uses native Windows APIs for hotkeys, focus tracking, and injection.
- Update installs should open the published installer asset, not auto-run downloaded bytes.

### macOS

- Default hold-to-record hotkey is <kbd>Option</kbd> + <kbd>Space</kbd>.
- API keys live in Keychain.
- The global hotkey needs no Input Monitoring permission. Accessibility is used for focused-text reads and text injection.
- Real macOS testing matters because permissions are part of the feature, not an edge case.
- Changes that touch hotkeys, injection, onboarding, setup, or key storage should be checked on macOS if they can possibly affect it.

### Linux (Omarchy / Hyprland)

- Default hold-to-record hotkey is <kbd>Ctrl</kbd> + <kbd>Super</kbd>.
- Global shortcuts must go through the XDG Desktop Portal; do not add input snooping or privileged helpers.
- API keys use Freedesktop Secret Service and must never be written to settings or SQLite.
- Do not edit Omarchy-owned files under `/usr/share/omarchy`; user Hyprland changes belong under `~/.config/hypr/`.

## Development Rules

- Keep Tauri. Do not replace the app shell with Electron.
- Keep API keys out of SQLite, logs, screenshots, fixtures, and test output.
- Use constants from [`../src-tauri/src/data/store/mod.rs`](../src-tauri/src/data/store/mod.rs) for store keys. Do not add raw string keys.
- Keep [`../tests/smoke/`](../tests/smoke/) as a contract. Fix app code when smoke tests fail.
- Keep dependencies lean. The app has a low idle RAM target.
- Follow existing Rust, Svelte, TypeScript, and shared CSS patterns before inventing new abstractions.
- If you change how data moves on or off device, document it clearly.
- Privacy-impacting logs must use redacted metadata only. Do not log dictated text, prompt bodies, snippet expansions, raw dictionary terms, API keys, or full local paths.

## File Size Expectations

These are guidelines, not religious law, but you should treat them seriously:

- Route files and settings components should stay under roughly 500 lines unless they are mostly static markup.
- Rust modules should stay under roughly 700 lines unless they are mostly tests or generated-style constants.
- If a UI file mixes persistence, keyboard handling, inspector layout, and modal editing in one place, split it.

## Testing

Run the checks that fit the change.

### Default test pass

```bash
npm test
```

### Other common commands

```bash
npm run check
npm run lint
npm run build
npm run test:rust
npm run test:smoke
npm audit --omit=dev --audit-level=moderate
```

### Dependency and security audit notes

- CI runs `npm audit --audit-level=moderate`.
- CI also installs and runs `cargo audit` against [`../src-tauri/Cargo.lock`](../src-tauri/Cargo.lock).
- Local work should run the same checks when practical, but `cargo audit` does not need to be preinstalled to make ordinary code changes.

### Targeted UI and state checks

```bash
python3 tests/OnePyFone.py --suite ui,state
```

On Windows, use `python` instead of `python3` if `python3` is not available in your shell.

Rules:

- Live API checks are opt-in.
- Never print API keys, clipboard contents, or real dictated text in test output.
- Keep [`../tests/smoke/`](../tests/smoke/) frozen.
- Add focused coverage in Rust tests, frontend unit tests, or
  [`../tests/browser/`](../tests/browser/) for real-session browser behavior.
- For UI-facing changes, use Playwright when it makes sense and say what you tested.

## Version Changes

When bumping the version, update all three files together:

- [`../package.json`](../package.json)
- [`../src-tauri/tauri.conf.json`](../src-tauri/tauri.conf.json)
- [`../src-tauri/Cargo.toml`](../src-tauri/Cargo.toml)

Do not hardcode version strings in the frontend.

## Review Notes

Whether work lands by direct commit or PR, the bar is the same:

- Keep the scope understandable
- Add or update tests when behavior changes
- Call out privacy, provider, hotkey, clipboard, updater, database, or platform impacts
- Say plainly if something was not tested

If you open a PR, target `master`. Do not open an intermediate PR into `dev` or
merge `dev` into `master`.

## Related Docs

<p align="center">
  <a href="ARCHITECTURE.md"><img alt="Architecture" src="https://img.shields.io/badge/Architecture-Overview-5b554a"></a>
  <a href="TESTING.md"><img alt="Testing" src="https://img.shields.io/badge/Testing-Guide-c44632"></a>
  <a href="RELEASE.md"><img alt="Release Process" src="https://img.shields.io/badge/Release-Process-7e7266"></a>
  <a href="ROADMAP.md"><img alt="Roadmap" src="https://img.shields.io/badge/Roadmap-Status-2b2422"></a>
</p>
