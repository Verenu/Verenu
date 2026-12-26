# Agent-guided verification

The completion gate selects checks from changes relative to `master` and explicit
task requirements. Exit codes are 0 for `verified`, 1 for `failed`, and 2 for
`incomplete`. Missing capabilities are gaps, never successful tests.

Before a long run, check the command's required flags, dependencies, and target
availability. If an attempt fails before exercising the target because of a
diagnosed invocation or setup error, correct it and run the check again. Record
both attempts, the cause, and the evidence supporting that diagnosis. Do not
classify an unexplained failure or timeout as a setup error merely because a
retry passed. A test that ran and failed remains unresolved until investigated;
report any remaining gap without waiting for permission to hand it off.

For local experiments, `scripts/verification/container/Dockerfile` extends the
machine's `verenu-dev:local` image with WebKitWebDriver and PulseAudio. Build it
with `docker build -t verenu-verification:local scripts/verification/container`.
This base image is machine-local, not a portable or pinned dependency.
`virtual-mic.sh COMMAND` starts a private PulseAudio server with only a null sink
and its monitor as the default source, then runs COMMAND. Run it inside a
disposable container without host audio devices or sockets and with networking
disabled. Play synthetic audio to `verenu_fixture` while the app records from
`verenu_fixture.monitor`. This fixture alone does not establish that Verenu
captured or transcribed audio; exercise the app and inspect its results.
Run its loopback self-test with:

```sh
docker run --rm --network none --user "$(id -u):$(id -g)" \
  -v "$PWD/scripts/verification/container:/fixture:ro" \
  verenu-verification:local sh /fixture/test-virtual-mic.sh
```

Linux echo cancellation has its own fixture that needs no container.
`scripts/verification/echo-room/room.sh` runs a command against a private
PipeWire server holding a simulated room: silent virtual speakers, a reverberant
path, and a microphone that ALSA can also open by name. It never contacts the
real server, devices, or defaults. Generate speech with `npm run dev:fixtures`,
build with `cargo test --lib --no-run`, then pass the printed test binary:

```sh
cd scripts/verification/echo-room
python3 measure.py TEST_BINARY ~/.cache/verenu/test-audio/{long,plain}.wav OUT_DIR
python3 faults.py TEST_BINARY ~/.cache/verenu/test-audio/{long,plain}.wav
```

`measure.py` compares the echo left with cancellation off and on, for the default
and a named microphone. `faults.py` kills Verenu, unplugs devices, and removes
`pw-record`, then checks the recording and leftover nodes. A simulated room does
not establish behavior with real speakers.

On an Omarchy machine, use the isolated agent desktop for real Hyprland
shortcuts and insertion. Build the worktree's app with `npm run build` and
`cargo build --manifest-path src-tauri/Cargo.toml --features custom-protocol --bin verenu`.
Start an agent desktop with the worktree mounted at `/project`. In that desktop,
run `sh /project/scripts/verification/container/prepare-omarchy.sh` to create
the private bindings file and load it into the private compositor. Run
`sh /project/scripts/verification/container/wayland/build-hold.sh` there to
build the synthetic shortcut driver. Copy the app to `/tmp/verenu-fixture`,
then launch `sh /project/scripts/verification/container/omarchy-virtual-mic.sh
/tmp/verenu-fixture` through the desktop launcher. These helpers refuse a
desktop with physical audio devices.

Before starting the desktop, run `sh scripts/verification/container/stage-parakeet.sh`
on the host. It downloads the public Parakeet V3 archive into ignored test
artifacts and checks its pinned checksum. In the desktop, run
`sh /project/scripts/verification/container/install-parakeet.sh` to verify it
again and install it into the disposable profile. The helper refuses to overwrite
an existing model. Select Parakeet V3 in Verenu and disable cloud cleanup for an
offline test. Start a fresh Verenu session with no earlier recordings. Focus a
private text field in another application,
then run `sh /project/scripts/verification/container/omarchy-speak.sh` in the
desktop. Inspect the target text and the app log, including the insertion result;
the onboarding success message alone does not prove external insertion. The
synthetic shortcut driver keeps its virtual keyboard alive until the app reports
completion, with a 25-second limit. If the limit expires, inspect the result and
report the test incomplete. Stop the owned desktop after the test. This does not
establish physical microphone or keyboard behavior.

```bash
npm run verify:task -- --task test-results/task.json --evidence test-results/outcomes.json
npm run verify:task -- --task test-results/task.json --require native,pipeline
npm run verify:task -- --inspect-only --task test-results/task.json
```

`--inspect-only` evaluates evidence without launching checks. `--base REF` changes
the comparison branch, and falls back to `origin/REF` when there is no local branch. Explicit requirements extend automatic selection. A
private task file contains acceptance criteria:

```json
{
  "require": ["session"],
  "acceptance": [{"id": "persist", "expected": "An edited Context survives backend restart"}]
}
```

The gate runs type checks/build, units, Rust tests/Clippy, renderer contracts,
real sessions, live pipeline checks, and native WebView tests when required.
Migration checks run existing database tests. Add regression coverage for a
specific migration and verify preservation of existing data; generic database
tests alone do not prove newly requested migration behavior.

Identity hashes tracked and untracked non-ignored source contents, paths,
deletions, and modes. Reports include that fingerprint and the worktree.
Commit SHA and dirty flags do not identify uncommitted changes. Further edits
invalidate evidence. The launcher passes this fingerprint to the worker when it
starts. Rust workers also embed a second fingerprint at compilation that covers
only the files the crate builds from, so a frontend, docs, or test edit needs a
session restart but no Rust recompile. Verification checks both. Add any new
path that Rust embeds from outside `src-tauri/` to `rustInputs` in
`scripts/verification/identity.mjs`.

Record that a criterion passed from the command line. `--observed` always records
a pass, so supply a failure through `--evidence` with `"status": "failed"`. The
gate fills in the fingerprint, worktree, and hash:

```bash
npm run verify:task -- --inspect-only --task test-results/task.json --evidence test-results/outcomes.json \
  --observed "persist=The edited name remained after restarting Rust" --artifact test-results/restart.png
```

The report it writes contains every record, so later runs can pass that report to
`--evidence`. Outcomes supplied through `--evidence` use this shape:

```json
{
  "records": [{
    "category": "acceptance",
    "criterion": "persist",
    "status": "passed",
    "worktree": "/absolute/current/worktree",
    "fingerprint": "current-source-sha256",
    "observed": "The same Context ID and edited name remained after restarting Rust",
    "artifacts": [{"path": "/absolute/evidence.png", "sha256": "file-sha256"}]
  }]
}
```

UI changes require an `inspection` record with `inspected: true`, observed states,
and screenshot artifacts. Native OS changes require `native-integration` evidence
from relevant disposable targets and affected platforms. WebView evidence cannot
satisfy that category. Supplied artifact hashes are checked. Agents must still
inspect images and describe observations accurately; a report cannot prove that
someone looked at a file.

Native evidence must include `platform` (`linux`, `darwin`, `win32`, or `android`)
and a `scope` array naming the capabilities actually exercised. A task can add
`native: [{"platform":"linux","scope":"shortcuts"}]` requirements. The gate
also derives capability requirements from hotkey, injection, permission, audio,
and window-integration source paths. Focused-text evidence cannot satisfy
shortcut activation or clipboard restoration. Manual native records are kept
alongside the automatic fixture evidence. Skipped or flaky acceptance outcomes
remain incomplete even when another record passes.

Workflow edits require `npm run test:ci`, which checks release and merge gates
and runs checksum-verified actionlint. Android edits require `npm run test:android`
with an Android SDK, NDK, JDK, and Rust Android target. This builds a real debug
APK and runs the JVM regression tests. It does not establish packaged inference
runtimes or device behavior.

## Owned sessions

```bash
npm run test:session:owned
npm run test:session:owned -- --live
npm run dev:fixtures
npm run dev:session -- --synthetic-seed
```

The owned suite generates WAVs, starts Rust, runs transport and Playwright flows,
restarts the backend with its isolated database, verifies persistence, and stops
only its own processes. Default runs use public synthetic settings without
installed customization. `--live` uses an isolated installed-configuration
snapshot and native credentials for the Node and provider checks. Browser and
restart checks always use a separate public synthetic session, including in
`--live` mode. The installed-configuration snapshot and all artifacts remain private.

Every `tests/dev-session/*.test.mjs` file runs sequentially within its runner,
with a fresh default-30 backend for each file. PR CI compiles the dev-session
backend once and shares it with every session runner. It uses two disjoint Node
shards on separate GitHub-hosted runners, alongside four Playwright shards per
desktop and phone project and the deterministic Linux checks. Each browser job also checks
restart persistence. Pull requests run only the jobs their changed files affect.
`scripts/ci/pr-plan.mjs` holds the rules, and a file it does not recognize runs
everything. `CI required` accepts a skipped job only when that plan skipped it.
Pushes to `master` run every job. Release checks use the same partitions;
the default local command still runs the complete suite.
`verify:task` runs eight Node and eight browser partitions sequentially.
Each retains the usual per-check timeout; all partitions must pass for the
session category to pass.
When a task requires both `session` and `pipeline`, the pipeline category runs
only its eight live Node partitions. Browser partitions use the same synthetic
session in both modes, so the session category's run covers them. A task that
requires `pipeline` alone still runs all sixteen.

The same workflow runs after merges to `master`, seeding dependency caches that
future PRs can restore. PR jobs restore Rust caches but do not save new ones,
so branch-specific caches do not crowd out caches usable by other PRs. A cache
is available only after its corresponding `master` job successfully saves it;
eviction or changed dependencies can still cause misses. Task-branch pushes do
not start a duplicate workflow.

PR Rust dev/test builds omit debugger symbols to reduce build, link, and cache
work. Debug assertions, overflow checks, and the test suite remain enabled, and
release artifacts keep their settings. Local dev builds keep line tables for this
crate, so panics and backtraces still name files and lines. Set
`CARGO_PROFILE_DEV_DEBUG=full` to inspect variables in a debugger.

Browser sessions compile one shared Tauri config and load their own identifier
and URL at startup, so a session on unchanged source reuses the last build.
Native-test sessions still compile their own config. To skip Cargo entirely,
build once and point sessions at the binary. Rebuild it after any source edit; a
stale binary fails the source identity check.

```bash
node scripts/build-dev-session.mjs --out /tmp/session-backend
VERENU_DEV_PREBUILT_BINARY=/tmp/session-backend/verenu npm run test:session:owned
```

To reproduce one CI partition:

```bash
npm run test:session:owned -- --suite node --shard 1/2
npm run test:session:owned -- --suite browser --project desktop --shard 1/4
npm run test:session:owned -- --suite browser --project phone --shard 1/4
```

The fast profile also runs in separate suite partitions, with Linux Clippy and
native regression checks on their own runner. A workflow contract checks that
the partitions cover every fast suite and Playwright case exactly once. Windows
Clippy, Rust tests, and dev-session tests run independently. macOS runs all three
and the native WebView test on one runner because GitHub limits concurrent Macs,
and reuses a cached build of the FluidAudio Swift helper. The existing
`All-in-one fast profile` status aggregates those jobs. Nightly release checks
use the same partitions against the exact release snapshot.

Files are sorted and assigned round-robin, so new Node files enter CI
automatically. Empty or invalid partitions fail. Safe reports record the
partition, per-file startup/test/stop/total milliseconds, browser startup and
test milliseconds, persistence milliseconds, and total elapsed time. CI logs
one progress line at each file start and completion; raw child output stays
private.

Structured reports
name every executed case and identify missing files. The optional live corpus is
the only permitted skip in a deterministic session. Browser verification requires
both desktop and phone projects and rejects any skipped case. Use
`npm run test:session:owned -- --update-snapshots` only to deliberately regenerate
visual baselines, inspect the images, and then rerun without that flag. CI never
updates baselines. The renderer registry also rejects unregistered smoke or
integration scripts; manual-only exclusions need a recorded reason.

The live corpus checks plain speech, punctuation, correction, vocabulary,
snippets, and longer speech against new history IDs, exact stored output, and
matching events. Existing deterministic Rust pipeline fixtures cover provider
errors, fallback, cleanup failure, caching, and snippets. Live calls are opt-in
because they incur provider cost.

New browser tests in `tests/browser/` use a shared real-session fixture and
desktop/phone projects with retries disabled. Failures retain private traces,
screenshots, and videos. Traces may contain ephemeral tokens and customization.
Never publish raw traces/access files. CI uploads structured reports by default.
The owned-session summary records only project, repository-relative spec path,
line, static test title, outcome, and retry count for each Playwright case. It
omits raw browser errors and reporter attachments. Failed attempts also retain
fixed error classifications, allowlisted assertion matcher names, validated source
locations, and JSON pointers to trace attachments in the private `playwright.json`
report. Assertion values, selectors, call logs, stack traces, attachment paths and
bodies are never copied. Unknown errors get a generic withheld-details summary.
Failed-attempt diagnostics survive a passing retry; retries still fail the gate.
Source paths must be canonical `tests/browser/` spec paths with ASCII letters,
digits, underscores and hyphens in directory/spec names. Credential prefixes,
URL/query/fragment syntax, controls and Unicode formatting characters are rejected.
Rejected paths become `null` in summaries and `unknown` in failure reports, with
no diagnostic location. The failure outcome and safe error summary remain intact.

Trace references are metadata only, not downloadable CI artifacts. The shared
regression action uploads only `tests/reports/` and deletes its isolated session
home on exit, including raw traces. References identify reporter-listed attachments
and do not prove file availability. Reproduce locally to inspect private traces. Do not
broaden uploads to recover raw traces, screenshots, videos, or session access files.

Owned Node regression failures include the static test title, repository-relative
test file, safe error type/code, and assertion source line when available. They
omit assertion values, error messages, console output, and private session paths.

Frozen smoke tests remain unchanged. A process-local adapter redirects their
fixed localhost URLs and screenshots to owned servers/directories. It changes
no assertions, responses, or app behavior. `--fresh-server` is a compatibility
flag; default servers are always fresh. `--no-server` requires an explicit
`--test-url` for your own renderer. Never point mock tests at a live worker.

## Native verification

```bash
npm run test:native:webview
npm run test:native:fixtures
npm run test:native:prerequisites
```

An isolated client connects to the embedded WebDriver in a native worker. The
WebDriver executes real native IPC. Tests check the actual WebView, Context reload
persistence, window geometry, and a screenshot. They do not prove external
insertion or shortcuts. `native-testing` is opt-in and forbidden in release
builds. Production capabilities contain no WebDriver permissions.

The Linux fixture starts an owned GTK entry and runs the existing AT-SPI test
against its PID. Unsupported platforms/missing displays return `incomplete`.
Shortcut and clipboard checks still need dedicated desktop targets. Record
Windows, macOS, and Hyprland/Wayland results separately. Xvfb cannot establish
Hyprland portal behavior.

For an isolated X11 fixture on a headless Linux host, provide both an
accessibility session bus and a window manager so the GTK entry can receive
focus. For example, with `dbus-run-session`, `xvfb-run`, and `openbox` installed:

```bash
dbus-run-session -- xvfb-run -a sh -c '
  openbox >/dev/null 2>&1 & wm_pid=$!
  trap "kill $wm_pid 2>/dev/null" EXIT
  npm run test:native:fixtures
'
```

This checks AT-SPI focused text under X11 only. It does not establish native
shortcut, permission, or Hyprland/Wayland behavior.

## Evaluate agents

```bash
npm run test:agent-evals -- --list
npm run test:agent-evals -- --agent-command '["agent-cli", "{prompt}"]' --trials 3
```

The pilot seeds Rust skip parsing, optional failure exit codes, and retry
evidence bugs. Each trial gets a disposable repository snapshot. The independent
grader remains outside that snapshot, confirms the seed fails, and checks
outcomes independently of agent-edited tests.

Results record correctness, false completion claims, missing reports, duration,
reported checks/skips, and reported provider cost. Cost/activity are
agent-reported. This pilot measures test-infrastructure fixes, not general
Verenu reliability. Extend it with independently graded Context, dictation, and
native scenarios before comparing overall agent quality. Private logs and
snapshots stay in ignored `test-results/`. No agent runs without a command.
