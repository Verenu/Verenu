# Verenu agent instructions

## Project model

Verenu is a Tauri 2 desktop dictation app for Windows, macOS, and Linux. The Rust
backend owns native integration, SQLite, settings storage, provider calls, and
the dictation pipeline; the Svelte 5 frontend owns the application UI. Keep
the app privacy-aware, lightweight, and offline-capable where the feature
allows it. Do not replace Tauri with Electron or turn the product into a web
app.

Contexts are the primary home for app and website targets, tone, cleanup
intensity, custom instructions, vocabulary, and snippets. Legacy Dictionary,
Snippets, and App Mappings pages remain for compatibility; do not build new
features on them without an explicit request.

## Before changing code

- Read the relevant docs and nearby implementation before making assumptions.
- Read `DESIGN.md` before adding or restyling frontend controls. Reuse shared
  buttons, dropdowns, motion, colors, and selectors. A plain single-choice
  dropdown is always `CompactSelect`, even where nearby code builds its own.
- Treat `docs/ROADMAP.md` as recorded bugs and future context, not approved
  scope.
- Check the `Unreleased` section of `docs/CHANGELOG.md`; the latest release is
  currently 0.18.0.
- Read the task-specific playbook in `Agent-Skills/` when one applies.
- For implementation, load `Agent-Skills/verify-work/SKILL.md` before handoff.

## Branches, commits, and files

- `master` is the only integration and release branch. Create short-lived
  branches from it and open pull requests directly into `master`; never use a
  `dev` integration branch.
- Use the worktree assigned by T3 Code and ordinary Git commands. Inspect the
  branch and diff before writes; stage only this task's files or hunks.
- Keep session data, ports, browser profiles, and build output separate. Never
  reuse another thread's running backend to verify changes to your own branch.
- Keep temporary plans, investigation notes, handoff reports, and release drafts
  outside the checkout. Use a task-specific directory such as
  `~/.local/state/verenu/agent-notes/<session-id>/` on Linux, or an equivalent
  user-local directory on other platforms. Report results in chat by default.
  Commit Markdown only when it documents the product or a reusable project
  procedure, or the user explicitly requests it. Test evidence stays in ignored
  `test-results/` as required by the verification tools.
- Use `apply_patch` for local edits. Never kill a process you did not start.
- Keep API keys, dictated text, clipboard contents, private screenshots, and
  local secrets out of code, logs, fixtures, commits, and test output.
- Every commit needs an agent co-author trailer. Do not add a co-author note
  at the bottom of a pull request description.
- Embed pull request screenshots and videos with `gh ... --attach`. Do not put
  them on a public file host or paste a bare link. To show the user an image,
  embed the local file in your reply instead of uploading it.

## Commands and verification

On Linux with Cargo 1.100 or newer and a copy-on-write filesystem such as
btrfs, `npm install` in a new worktree also reuses third-party crates that
another worktree already compiled, so run it before the first `cargo` command.
After a cold build, or one that added dependencies, share the result with
`npm run cargo:seed -- --save`. Dev sessions do both automatically.

```bash
npm install
npm run tauri dev
npm run check
npm run lint
npm run test:rust
npm test
npm run test:smoke
```

- `npm run check` is the minimum frontend check. Use `npm run lint` when Rust
  or frontend linting is relevant.
- Other agents often build on this machine at the same time. Run Cargo through
  `npm run cargo -- <command>`, which limits build jobs to the free CPU and
  memory. The `verenu` crate needs about 3 GB to compile, so on Linux it also
  waits for one of a few machine-wide slots; a pause at `Compiling verenu` is
  that queue, not a hang. `CARGO_BUILD_JOBS` and `VERENU_APP_BUILD_SLOTS`
  override the limits.
- Use `npm run cargo -- test --manifest-path src-tauri/Cargo.toml <test_name>` for a
  focused Rust test, and `npm run test:unit` for focused frontend tests.
- `npm test` runs the deterministic fast profile. Live API and native profiles
  are opt-in; do not require credentials for ordinary checks.
- Keep `tests/smoke/` frozen. Fix application code when those contracts fail.
- Changes involving hotkeys, injection, permissions, onboarding, or Keychain
  need macOS verification when practical.
- For UI changes, use the relevant Playwright or integration test and report
  any skipped manual verification.
- For browser-verifiable changes, launch your own `npm run dev:session` and
  inspect the changed flow yourself at desktop and phone widths. Read
  `docs/DEV_SESSIONS.md`; do not hand routine browser verification to the user.
- Run `npm run test:dev-session` against that session. Dictation changes also
  require synthetic audio through the production pipeline with live providers
  when configured. Record missing credentials or skipped native checks honestly.
- Add focused regression coverage for the behavior you change. Restart the
  dev session after Rust edits; its backend does not watch source files.
- Run `npm run verify:task` with task acceptance criteria and observed outcomes
  before handoff. See `docs/AGENT_VERIFICATION.md`. Automatic checks are a minimum.
- Evidence must match final source and this worktree. Skips and missing
  capabilities are incomplete. A test failure or timeout followed by a pass
  remains unresolved unless its cause is established. A diagnosed invocation
  or setup error before the check exercised its target may be corrected and the
  check rerun; record both attempts and the evidence for the diagnosis.
- A platform nobody can reach from here, or a one-off timeout that passed on
  rerun, is reported and handed off, not waited on. For a timeout, first check
  that its log gives no cause and that the diff cannot reach the failing code.
  List the gap as unverified in the pull request, and mark it ready when no other
  gap or blocker is left. See
  "Incomplete is a finished state for some gaps" in
  `Agent-Skills/verify-work/SKILL.md`.
- Native WebView/IPC tests do not prove OS shortcuts, permissions, clipboard
  insertion, or focus restoration. Record separate platform checks.

## Safety and contracts

- Store API keys only in the native credential store. Never put secrets in
  SQLite, `settings.json`, logs, or IPC responses. Use store-key constants from
  `src-tauri/src/data/store/mod.rs`, not raw key strings.
- Keep frontend settings types in `src/lib/settings.ts` synchronized with
  backend validation and store constants.
- Update application versions together in `package.json`,
  `src-tauri/tauri.conf.json`, and `src-tauri/Cargo.toml`.
- Release installers belong under `installers/<version>/` with matching
  checksums; the scheduled nightly release reads `master`. Run the manual
  installer workflow from `master` for a production build.
- The Windows low-level hotkey callback must return quickly, with pipeline work
  spawned outside the hook. Never hide the pill window; hidden WebView state
  events can be lost.
- Text injection is clipboard-based and must restore focus and selection safely.
- Linux's primary desktop target is Omarchy Quattro on Hyprland/Wayland. Use
  XDG Desktop Portal GlobalShortcuts, Hyprland IPC, PipeWire, and Secret
  Service; never replace them with `/dev/input`, uinput/ydotool, root helpers,
  or edits below `/usr/share/omarchy`.
  Do not log raw dictated or cleaned text.
- Preserve exact selectors asserted by `tests/smoke/`, including accessibility
  roles and required classes, when changing the UI.

## Useful references

- Architecture and testing: `docs/ARCHITECTURE.md`, `docs/TESTING.md`
- Contribution and release flow: `docs/CONTRIBUTING.md`, `docs/RELEASE.md`
- Privacy: `docs/DATA_AND_PRIVACY.md`
- Shared frontend controls: `DESIGN.md`, `src/ui.css`
- CI and PR policy: `.github/workflows/`, `.github/pull_request_template.md`
