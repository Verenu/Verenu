# Release Process

This document is the practical release checklist for Verenu. For release note wording, use [`../Agent-Skills/Release_Description_Writing.md`](../Agent-Skills/Release_Description_Writing.md).

## Branch Flow

1. Merge reviewed pull requests directly into `master`.
2. Keep `master` green with the required CI checks.
3. The scheduled morning nightly release inspects `master` and publishes the
   next prerelease when enough changes have accumulated. See
   [Nightly releases](#nightly-releases) for how it recovers from failures. A
   nightly tag alone does not mean a release was published.
4. Run the manual installer workflow from `master` when an on-demand
   production build is needed; it builds the ref selected at dispatch.

## Nightly Releases

`morning-release.yml` builds and publishes the nightly.
`nightly-follow-up.yml` runs after every attempt and decides what happens next.

- **Start.** GitHub starts scheduled workflows hours late, so there are four
  starts each morning. The first one builds. A later one does nothing if a nightly
  was published in the last 12 hours, if one is still running, or if one failed on
  the same commit. It tries again if `master` changed since the failure.
- **Checks.** Lints, dependency audits, and the Mac tests are not run again if they
  passed in PR Checks for exactly the same `master` commit. All other tests always
  run on the nightly version, because some failures only happen there.
- **Dependency advisories.** A new advisory is a warning if the last published
  nightly has the same problem, and stops the release if this nightly would add it.
  PR Checks fails on both.
- **Retries.** Only failed jobs run again. A job that got no runner, which happens
  to Macs, can wait again up to 15 times. Any other job, including one that ran
  out of time, gets one second chance. Nothing is published while a required
  check fails.
- **Failure issue.** When the retries are used up, one GitHub issue names the job
  and the test. Later failures update it, and the next published nightly closes it.

PR Checks and the nightly use one pinned Rust version, because a new Rust release
can add lints that fail unchanged code. To move to a newer one, replace the version
after `dtolnay/rust-toolchain@` in `.github` in a pull request. The Windows pin and
the stable installer workflow are separate.

## Release Analytics Configuration

Both desktop release workflows validate analytics configuration before
starting installer builds, and the release build itself fails if analytics
configuration is missing. Configure the repository Actions secret
`POSTHOG_PROJECT_TOKEN` with the project's public PostHog ingestion token. Do
not use a personal or admin API key. The optional Actions variable
`POSTHOG_HOST` sets the HTTPS ingestion base URL; it defaults to
`https://us.i.posthog.com`.

Local builds may omit analytics configuration and remain analytics-off at the
transport layer. The app's analytics opt-out remains available in all builds.
The nightly's Android job uses the same preflight and required-build setting.

## Version Bump

Update these three files together:

- [`../package.json`](../package.json)
- [`../src-tauri/tauri.conf.json`](../src-tauri/tauri.conf.json)
- [`../src-tauri/Cargo.toml`](../src-tauri/Cargo.toml)

The version strings must match exactly. The frontend reads the version dynamically through Tauri, so do not hardcode release versions in Svelte files.

## Pre-Release Checks

Run the practical local gate:

```bash
npm install
npm run check
npm run lint
npm test
npm run test:rust
```

For UI-affecting work, also run the relevant Playwright smoke or integration tests. For provider, permission, injection, updater, hotkey, or installer changes, run the matching platform checks. Do not pretend a desktop integration was tested if it was only type-checked.

## Build Installers

The manual GitHub Actions workflow [`../.github/workflows/build-installers.yml`](../.github/workflows/build-installers.yml) builds the ref selected at dispatch:

- Windows NSIS installer
- Windows MSI installer
- macOS Apple Silicon DMG
- macOS Intel DMG
- Linux x86_64 AppImage (built on Ubuntu 22.04 for conservative glibc compatibility)
- Arch Linux x86_64 pacman package (beta, built from the same AppImage for Omarchy/Hyprland)

Linux nightly releases include both the AppImage and the Arch package. Arch package
versions replace the app version's prerelease hyphen with an underscore because
`pkgver` forbids hyphens. The updater converts that name back for comparison.
Both files must be present before publication and included in `SHA256SUMS.txt`.

The Linux updater detects ownership of the running executable and `APPIMAGE`.
The official `verenu` pacman package updates through `pkexec pacman -U` after a
verified download and SQLite backup. Polkit and a running desktop authentication
agent are required. Pacman's local signature policy, locks, and dependency checks
remain active. Verenu never runs a system update or removes a pacman lock.
AUR packages with other names remain under their package manager's control.

Portable AppImages update in their current folder with an atomic replacement and
retain `<image>.previous` for manual rollback. The folder must be writable and
support hard links. Verenu restarts by itself after either installation succeeds,
once no dictation is running and nothing typed in Verenu is unsaved. Download,
checksum, backup, or authorization failures keep the running app open and allow
another attempt. The updater only sees releases with a `SHA256SUMS.txt`, and only the
files with exactly one valid entry in it. Other Linux installs offer a download.

The release folder should contain:

- `Verenu_<version>_x64-setup.exe`
- `Verenu_<version>_x64_en-US.msi`
- `Verenu_<version>_Apple_Silicon.dmg`
- `Verenu_<version>_Intel.dmg`
- `Verenu_<version>_x86_64.AppImage`
- `verenu-<version>-1-x86_64.pkg.tar.zst` (beta)
- `SHA256SUMS.txt`

Installer artifacts are committed under [`../installers/`](../installers/) with a versioned subfolder and also attached to the GitHub Release.

## Android APKs

The nightly release publishes `Verenu_<version>_android_arm64-v8a.apk`. The manual
installer workflow for stable releases does not build Android yet. Phones use the
same updater, channel setting, and checksum rules as the desktop app. See
[Updates](ANDROID.md#updates) for what the user sees.

### Signing key

Android only installs an update signed with the same key as the installed app.
Losing the key, or replacing it, means every user must uninstall Verenu and lose
their data. Use one key for nightly and stable builds, and keep an offline backup.

Create it once, on a trusted machine:

```bash
keytool -genkeypair -keystore verenu-release.jks -storetype PKCS12 \
  -alias verenu -keyalg RSA -keysize 4096 -validity 10000 -dname "CN=Verenu"
base64 -w0 verenu-release.jks | gh secret set ANDROID_KEYSTORE_BASE64
gh secret set ANDROID_KEYSTORE_PASSWORD
gh secret set ANDROID_KEY_ALIAS --body verenu
```

Without `ANDROID_KEYSTORE_BASE64`, the nightly skips Android with a warning and
publishes the desktop files as before. With it, a failed Android build is tried
again only if something else failed too. The desktop files are published without the
APK, and the run shows a warning.

### Build one locally

`scripts/android-release.mjs` is what the nightly runs. `build` needs no secrets.
`sign` aligns, signs, and names the APK, then refuses one with the wrong package,
version, ABI, or missing inference runtimes.

```bash
node scripts/android-release.mjs build
node scripts/android-release.mjs sign release-assets
```

### Version code

Every build of one version has the same Android `versionCode`, which is Tauri's
default (`0.21.3` is `21003`). Android accepts an equal code, so a nightly updates
to the next nightly, and `0.21.0-nightly.*` updates to a stable `0.21.0` no matter
which was built first. A build counter would block that second move. Android refuses
a lower code, so someone on a `0.22.0` nightly who picks stable waits for `0.22.0`.

### File names

The updater only accepts these exact names, on a release from `master`:

- `Verenu_<version>_android_arm64-v8a.apk` for ARM64 phones.
- `Verenu_<version>_android_x86_64.apk` for x86_64 devices. Not published.
- `Verenu_<version>_android_universal.apk` as a fallback for both. Not published.

The version must match the app's version. The APK needs an entry in
`SHA256SUMS.txt`. The updater does not ask GitHub's API, which allows a whole
network only 60 requests an hour. It reads `releases.atom`, the redirect of
`releases/latest`, and `SHA256SUMS.txt`. Upload that file with the release, and
replace it when you replace or add a file.

### Add Android to stable releases

Build the APK in the stable workflow with the same script and key, then attach it
to the release. Nothing changes in the app. While no stable release has an APK,
Verenu for Android stays on beta and locks the **Beta updates** switch. Once one
does, installed nightlies unlock the switch by themselves. Beta stays on until the
user turns it off. Someone who turned it off earlier moves to the stable build.

### Google Play

This is for APKs installed outside a store. Google Play does not let an app update
itself, and restricts `REQUEST_INSTALL_PACKAGES`. A Play build would have to leave
out that permission, the daily check, and the in-app installer.

## Hashes

After placing the installers in the correct version folder under [`../installers/`](../installers/), regenerate hashes from that folder:

```bash
shasum -a 256 *.exe *.msi *.dmg *.AppImage *.pkg.tar.zst > SHA256SUMS.txt
```

On Windows PowerShell, generate the same file with:

```powershell
Get-ChildItem *.exe,*.msi,*.dmg,*.AppImage,*.pkg.tar.zst | ForEach-Object {
  $hash = (Get-FileHash $_ -Algorithm SHA256).Hash.ToLower()
  "{0} *{1}" -f $hash, $_.Name
} | Set-Content SHA256SUMS.txt
```

On Windows PowerShell, verify a file manually with:

```powershell
Get-FileHash .\Verenu_<version>_x64-setup.exe -Algorithm SHA256
```

The hashes in `SHA256SUMS.txt`, the committed files, GitHub Release assets, and release notes must agree. Mark the Arch package as a beta in release notes until its Omarchy/Hyprland install path has received user testing.

## Release Notes

Release notes should include:

- A plain title: `Verenu <version> - <tagline>`
- A short app blurb.
- Version-specific changes.
- Evergreen features.
- Getting started steps.
- Default shortcuts.
- Lightweight and local positioning.
- VirusTotal links for all four installer files.

Do not include API keys, local paths, private screenshots, private user text, or maintainer-only secrets in release notes.

## Post-Release Checks

- Download each uploaded installer from GitHub Releases.
- Verify each hash against `SHA256SUMS.txt`.
- Open the app on Windows and macOS when possible.
- Confirm first-run setup can save an API key without exposing it.
- Confirm the release docs and installer folder match the shipped version.

## Related Docs

<p align="center">
  <a href="CHANGELOG.md"><img alt="Changelog" src="https://img.shields.io/badge/Project-Changelog-c44632"></a>
  <a href="TESTING.md"><img alt="Testing" src="https://img.shields.io/badge/Testing-Guide-5b554a"></a>
  <a href="macos-code-signing.md"><img alt="macOS Signing" src="https://img.shields.io/badge/macOS-Signing-7e7266"></a>
  <a href="README.md"><img alt="Docs Index" src="https://img.shields.io/badge/Docs-Index-2b2422"></a>
</p>
