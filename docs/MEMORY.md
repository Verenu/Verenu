# Memory

The goal is under 50 MiB for the whole of Verenu while it sits in the tray,
counting every process it starts.

## Measure it

```bash
npm run tauri -- build --no-bundle
node scripts/measure-memory.mjs --app src-tauri/target/release/Verenu
```

Pass `--app` twice to compare two builds. They take turns, so a slow change in
the machine reaches both. Each launch gets a copy of a private profile with
2,000 made-up history entries, a mock provider on this computer, and no sync,
analytics, install ID or service checks, so nothing in it reaches Verenu's
server. It never opens your Verenu data and
makes no provider calls. `--out` saves every sample.

Do not run it on a desktop where you use Verenu. It opens and closes windows,
and a second launch would talk to the wrong one. On Windows, every copy of Verenu
ends the one that runs, whatever its version or folder. Use a separate session or
a virtual machine. The dictation needs a microphone that hears something. On a
machine without one, feed a virtual device with `--play`, or leave the last two
states out with `--skip-dictation`.

The script measures four states, three times each a second apart, and keeps the
middle one:

1. 20 seconds after a fresh launch, with the window open
2. 30 seconds after closing the window to the tray. On Linux and
   macOS, Verenu turns into a fresh copy without the web engine about 15 seconds
   after the window closes
3. 5 seconds after a dictation through the mock provider
4. 3 minutes after that

It also times launch to window, reopening the window (not on Windows), the start
of a dictation, the pill (Linux only) and stop to finished text. Report the median and the range
of at least five launches.

## What the numbers mean

The three systems do not count memory the same way, so compare a system only
with itself.

| System | Metric | Differences |
| --- | --- | --- |
| Linux | `Pss` plus `SwapPss` from `/proc/PID/smaps_rollup` | Each shared page is divided by the processes that map it. Library pages cost less on a desktop where other apps use the same libraries. |
| Windows | Working set from `QueryWorkingSet`, each shared page divided by its share count | The closest there is to PSS. Windows counts at most seven sharers, so widely shared system pages come out too large, never too small. Memory that Windows moved out of the working set is not included; the saved samples also have the commit size. |
| macOS | Physical footprint (`ri_phys_footprint`), the Memory column of Activity Monitor | Includes compressed and swapped memory and the graphics memory a process owns. Leaves out clean file pages such as library code, which PSS counts. |

Helper processes are not always children of Verenu:

- **Linux:** WebKit's web and network processes are descendants. Processes that
  left the tree are found by a marker in their environment.
- **Windows:** WebView2's helpers are descendants of its browser process. That
  one is recognized by its data folder, which belongs to this run alone.
- **macOS:** launchd starts WebKit's helpers. The script asks the system which
  app is responsible for each one.

The totals on Developer > Resources and in [LINUX_MEMORY.md](LINUX_MEMORY.md)
are measured in other ways. That document's 41 to 63 MiB are anonymous memory
only and leave out libraries and other file pages.

## Keep the program itself small

The Linux release holds about 35 MB of code. The tray uses about 3 MB of it and a
dictation another 5 MB, but the linker spreads those over the whole file. Linux
reads and maps code in blocks of 64 KB around each function, so a few thousand
small functions used to keep 20 to 30 MB in memory.

`src-tauri/linux/first-code.txt` lists those functions, and `build.rs` tells the
linker to put them next to each other in x86-64 release builds. The list is
allowed to age: a name that no longer exists is ignored, and a missing function
costs at most 64 KB. Write it again when the tray has grown by a few MB for no
other reason, for example after a large dependency update:

```bash
CARGO_PROFILE_RELEASE_STRIP=false npm run tauri -- build --no-bundle
node scripts/first-code.mjs prepare src-tauri/target/release/Verenu /tmp/first-code
```

The script prints what to do next. Run Verenu with its own data folder, away from
your desktop, as for the measurements above.
