# Troubleshooting

This page covers common install, setup, dictation, and development problems.

## Install Warnings

Verenu is distributed outside app stores and may not be signed with a paid platform certificate.

On Windows, SmartScreen may show "Windows protected your PC". Click **More info**, then **Run anyway** if you trust the release source.

On macOS, Gatekeeper may block first launch. Right-click Verenu, choose **Open**, then confirm. If that is unavailable, use **System Settings > Privacy & Security > Open Anyway**.

Download installers from GitHub Releases or the tracked [`../installers/`](../installers/) tree. Verify hashes with `SHA256SUMS.txt` when in doubt.

## Setup Cannot Save An API Key

- Check that the key was copied without extra spaces.
- Try saving only one provider key first.
- On macOS, choose **Always Allow** if Keychain prompts for access.
- If a key keeps failing after it was saved, clear it in Settings and save it again.

API keys should never appear in logs, screenshots, issues, PR comments, or exported test output.

## Linux shortcuts are unavailable

Home and Settings > General show whether the desktop actually registered the
dictation shortcut. Registration failures retain the failing step, the portal's
reason, and recovery guidance. Verenu retries automatically and clears the
message after shortcuts reconnect.

If the details say `An app id is required`, the desktop portal could not identify
Verenu. Reinstall a release containing the Linux portal identity fix and restart
the app. Changing the key combination cannot repair this error.

For a missing or unresponsive portal, check that `xdg-desktop-portal` and
`xdg-desktop-portal-hyprland` are installed and running in the Hyprland session.
If a shortcut request was denied or cancelled, allow Verenu in the desktop
shortcut prompt. A conflict message instead names the alternate shortcut or
asks you to choose another combination.

## Dictation produces no text

Verenu intentionally rejects recordings that are too short or too quiet. The pill shows the reason instead of failing silently.

- Hold the hotkey for more than about 0.7 seconds.
- Check the microphone input device.
- Open Settings -> Microphone & sound and check the selected microphone, microphone gain, and noise reduction settings.
- Watch the floating pill bars while speaking. No movement usually means the app is not receiving usable audio.

## Echo cancellation does not remove speaker audio

Echo cancellation is available on Linux only and is off by default. Turn it on in
Settings > Audio. If it could not run, the reason appears under the switch.

- Verenu reads what is playing with `pw-record`, which comes with PipeWire's
  command-line tools. Dictation still records if it is missing.
- Only the default output is cancelled. Sound that an app sends to another
  output is not.
- Loud, distorting speakers leave some echo behind. Lowering the volume helps
  more than any setting.
- With playback running, Verenu keeps up to three seconds of the recording in
  memory to learn the echo before it cleans the first words. The microphone is
  open only while you dictate.

## Microphone gain is pinned at 8x

Microphone gain is a digital boost applied after your system's input volume. If you
need 8x to be heard, the system input volume is almost always too low. Boosting in
Verenu also multiplies room noise and clips loud speech, and noise reduction cannot
undo clipping. Raise the system level first, then lower the slider (most setups need
1-4x).

On Linux with PipeWire and WirePlumber, check the whole chain:

```bash
wpctl get-volume @DEFAULT_AUDIO_SOURCE@   # target roughly 0.4-0.8, not MUTED
wpctl set-volume @DEFAULT_AUDIO_SOURCE@ 0.6
amixer -c <card> sget Mic                  # USB mics often have a separate hardware capture gain
```

A PipeWire volume near zero, or a hardware capture control at 0, can look like a
dead microphone and is the usual reason people push the slider to the maximum.
WirePlumber remembers the level per device, so it only needs setting once.

To see how hot the signal is, dictate a sentence and read the session log
(see "Session logs for agents"). Each recording writes one line:

```text
audio: input levels gain=2.0x raw_rms=-31.0 dBFS raw_peak=-12.4 dBFS boosted_peak=-6.4 dBFS clipped=0.00% of loud samples
```

Aim for `boosted_peak` between about -12 and -3 dBFS. `clipped` is the share of
loud samples (above about -20 dBFS after gain) that hit full scale; at 1% or more
the recording also logs a warning. If `raw_peak` is already near 0 dBFS
(or the gain is 1x), the microphone itself is too hot: lower the system volume or
the device's hardware gain. Otherwise lower the gain. A `raw_peak`
below about -30 dBFS means the system input volume should go up. These lines record
levels only, never audio or text.

## macOS Permissions

macOS needs permissions for real use:

- Microphone for recording.
- Accessibility for text injection and focused text reads.

If Microphone or Accessibility permissions look granted in System Settings but Verenu behaves as if they are missing:

1. Fully quit Verenu.
2. Reopen Verenu from the installed app location.
3. In Settings, use the permissions tools to reset stale grants if needed.
4. Grant permissions again when prompted.

For local macOS developer builds, see [macOS code signing](macos-code-signing.md).

## Text Goes Into The Wrong App

Verenu captures the focused app before provider calls start, then tries to restore focus before paste. If injection lands somewhere unexpected:

- Avoid switching targets until the pill finishes processing.
- Check whether the target app blocks clipboard paste or synthetic key events.
- On macOS, confirm Accessibility permission.
- On Windows, try a standard text editor to separate app-specific behavior from Verenu behavior.

## Cleanup Output Is Too Edited

Change cleanup intensity in [Cleanup Levels](CLEANUP_LEVELS.md):

- **Off** to keep the raw transcript.
- **Light** for filler removal only.
- **Medium** for normal cleanup.
- **Strong** for concise rewriting that preserves important details.

For app-specific behavior, configure [Contexts](CONTEXTS.md) so code editors, chat apps, and email clients can use different cleanup settings.

## Development Server Problems

Use the Tauri dev command for full desktop behavior:

```bash
npm run tauri dev
```

Use the frontend-only server when you only need browser-based UI tests:

```bash
npm run dev
```

If Playwright or smoke tests behave strangely, restart with a fresh server:

```bash
python3 tests/OnePyFone.py --suite ui,state --fresh-server
```

On Windows, use `python` instead of `python3` if `python3` is not available in your shell.

## Session logs for agents

Verenu automatically writes redacted logs under its app data directory:

| Platform | Folder |
| --- | --- |
| Linux | `${XDG_CONFIG_HOME:-$HOME/.config}/Verenu/logs/` |
| macOS | `~/Library/Application Support/Verenu/logs/` |
| Windows | `%APPDATA%\Verenu\logs\` |

Each app launch starts new `session-<UTC timestamp>-<UUID>-<part>.log` files.
The in-app recent log buffer starts fresh on launch; historical files remain.
Parts rotate at 8 MiB. Files older than 30 days are removed on the next write
at startup and hourly while logs are being written. A 256 MiB folder budget
also removes the oldest inactive files, so heavy logging can shorten retention.
Files still owned by another running instance are never deleted.

Writes run on a separate thread, batching for up to 250 ms or 64 KiB. They
flush to the operating system without forcing a physical disk sync per batch.
An abrupt crash can lose the last queued batch. The queue holds at most 1,024
records, each capped at 16 KiB; overload drops records rather than delaying
dictation. The next successful batch reports omitted records.

Disk space is checked at most every five seconds during normal writes.
Logging pauses below 256 MiB free and resumes at 512 MiB free. Disk/query
errors also pause writes, with retries no more often than every five seconds.
Logs during a pause are discarded, not accumulated in memory. The in-app
recent buffer remains available. Normal shutdown requests a bounded flush.

For diagnosis, inspect the newest session and relevant prior sessions. Default
logs include application info, warnings, and errors, plus dependency warnings
and errors. Developer verbose logging also includes dependency info and debug
records when explicitly enabled. Logs can contain operational details;
review them before sharing. Never put keys or dictated content into an issue.

New log lines include the Rust subsystem in brackets after the level. Older
files do not. The repeated html5ever "foster parenting not implemented"
warning is kept once per process; subsequent occurrences are counted in the
agent log query. Other parser warnings remain visible. The query also counts
dependency info messages filtered while verbose logging was off. The query's
`file_records_dropped_this_process` also reports file-writer losses immediately,
even if the writer never recovers to write an omission marker.

With an existing explicit local agent grant, run:

```bash
npm run agent -- diagnostics.logs '{"subsystem":"pipeline","level":"warn","limit":200}'
```

This searches the current process's retained structured logs. Values that could
hold private text appear as `…`; the log files above hold the full redacted line. `since_ms` is inclusive, `until_ms` is
exclusive, and both use UTC Unix milliseconds. Check `matching_retained`,
`omitted_by_limit`, `oldest_retained_ms`, and `evicted_since_reset` before
concluding that a log is missing. The query is limited to 1,000 newest matches;
the ring holds up to 4,000 and is cleared on diagnostics reset or restart. The
snapshot exposes only the newest 50 warnings and errors. For older launches, read the files above;
the optional historical diagnostics journal stores aggregate failure metadata,
not log lines. A writer omission marker means disk logs have a gap.

`diagnostics.snapshot` starts with `problems`, and `diagnostics.dictations`
lists what happened to each dictation; see
[Diagnose a problem](AGENT_CONTROL.md#diagnose-a-problem). The snapshot also
contains recent pipeline traces, failure groups, and operation metrics. Its pipeline spans are separate from ordinary log lines:
most log lines do not carry a trace ID, so use timestamps and pipeline generation
markers cautiously when correlating concurrent runs. Frontend IPC metrics live
in the Diagnostics console for that WebView and are not part of the agent API or
session files. Frontend console errors are likewise not captured by the backend;
inspect the relevant WebView or private dev-session output when investigating
frontend-only failures. A missing entry in any one source is not proof of success.

Browser dev sessions write only to their private `<session>/data/logs/` folder,
as described in [dev sessions](DEV_SESSIONS.md). They do not write to the
installed app's logs.

## Reporting A Problem

Use the GitHub issue forms. Include:

- OS and version.
- Verenu version.
- Provider and model names, not API keys.
- What you expected.
- What happened.
- Test commands or manual steps you tried.

Do not include private dictated text, API keys, emails, full local paths, screenshots with private content, or log excerpts containing private content.

## Related Docs

<p align="center">
  <a href="INSTALL.md"><img alt="Install" src="https://img.shields.io/badge/Install-Guide-7e7266"></a>
  <a href="FIRST_DICTATION.md"><img alt="First Dictation" src="https://img.shields.io/badge/First-Dictation-c44632"></a>
  <a href="DATA_AND_PRIVACY.md"><img alt="Data And Privacy" src="https://img.shields.io/badge/Data-Privacy-5b554a"></a>
  <a href="SUPPORT.md"><img alt="Support" src="https://img.shields.io/badge/Support-Issues-2b2422"></a>
</p>
