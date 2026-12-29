---
name: verify-work
description: Verify a Verenu implementation before handoff, including bug fixes, UI, persistence, dictation, and native integration. Do not apply to read-only research.
---

# Verify Verenu work

Read `docs/AGENT_VERIFICATION.md` for report formats and commands.

1. Translate the request into observable acceptance criteria in a private task
   file under `test-results/`. Reproduce reported bugs before editing when
   practical. Record why reproduction was unavailable.
2. Select checks using `npm run verify:task`. Automatic requirements are a
   minimum; extend them for affected callers and platforms.
3. Add regression coverage that catches the original behavior when practical.
   Never weaken assertions, skip broken behavior, raise budgets, substitute
   mocks, or edit frozen smoke contracts to produce a passing result.
4. Inspect changed flows in your own real Rust-backed session. Check relevant
   failure, recovery, reload, and restart states. Inspect screenshots yourself.
   Capture desktop/phone views for UI changes. Use public synthetic seeds for
   shareable evidence. Keep access files and traces private.
5. For dictation, exercise relevant synthetic fixtures through the production
   pipeline. Check output, completion events, and the exact new history row.
   Require live checks when configured. Skips prove no provider behavior.
6. Native WebView tests establish WebView/IPC/window behavior only. Shortcuts,
   external insertion, clipboard/selection restoration, permissions, and mic
   behavior need affected-platform fixtures. For isolated Omarchy audio and
   shortcut fixtures, see `docs/AGENT_VERIFICATION.md`. Phone widths do not
   prove Android.
7. Run the completion gate against final source. Restart Rust workers after
   edits. Fix failures and inspect traces. A passing retry does not resolve an
   unexplained test failure or timeout. For a diagnosed invocation or setup
   error before the check exercised its target, correct it and rerun; record
   both attempts and the evidence for the diagnosis. Rerun affected checks
   after further edits.
8. Record criteria that passed with `--observed "ID=OUTCOME" --artifact PATH`
   instead of writing evidence JSON by hand. It always records a pass. Record a
   failure through `--evidence` with `"status": "failed"`.

Only call work verified when the report says `verified` and acceptance outcomes
have evidence. If a required platform, credential, or fixture is unavailable,
hand off as `incomplete`, naming missing checks and completed verification.
Do not call incomplete work verified or delegate routine available browser
checks to the user.

## Incomplete is a finished state for some gaps

Two gaps never close by waiting. Neither keeps a pull request in draft, and
neither is a question for the user:

- **A platform with no reachable device, emulator, or machine.** CI covers what
  it can. List the missing platform and capability as unverified.
- **A CI or test timeout that passed on rerun with no cause in its logs.** Read
  the failed attempt's log and check whether the diff can reach the failing
  code. If neither gives a cause, record the job, the error, and "cause
  unknown". Do not claim a cause.

When these are the only gaps left, put them under a "Not verified" heading in
the pull request, mark it ready for review, and finish. The user decides whether
to merge. A check that fails repeatedly, or a failure the diff could have
caused, is a blocker to fix, not a gap to list. When one part of a request is
blocked, finish the other parts before you hand off.

Handoff includes changed behavior, source identity, checks, gaps, and evidence.
For UI changes, inspect before/after screenshots for private data, then embed them
in the pull request with `gh pr create|edit|comment --attach "FILE#ALT TEXT"`.
