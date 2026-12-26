# Review routes

Choose an available route that respects the user's reviewer choice and project
review rules. Carry prior findings/responses across routes. Reviewers report
findings; the implementation owner verifies and fixes them. Use babysit-pr's
discovery limit and enforced deadline for every attempt. Start review while CI
runs; use local review promptly if a remote route is silent or unreliable.

## Custom/delegated reviewer

Read the named skill and use its documented interface. For a stale path, search
project skills and canonical settings once; do not invent a command or install
a review backend during an unrelated PR task. Use t3-workflow for delegation.
Request read-only full-diff review with concrete triggers, file/line locations,
all actionable findings together, and an explicit verdict. Consume the result.

## Repository AI reviewer

Inspect the live workflow for triggers, completion, reviewed SHA, partial
findings, and timeout. Reuse an existing run for this head. A green wrapper,
acknowledgement, or empty comment list is not a completed clean verdict.
Inspect state/comments/logs. Trusted-base runner code means a fix in the PR
cannot repair its own runner until the base includes it. Fall back and disclose.

## GitHub Codex

When enabled and no current-head review exists, request once with
`@codex review` in a PR comment. Plain `@codex` starts a coding task;
CLI `/review` is a different interface. Read submissions, threads, comments,
and bot reactions tied to this request/head. Eyes only acknowledges receipt;
COMMENT reviews may leave `reviewDecision` empty. After fixes, request the
new head once unless automatic review already started.

## Local Codex

Check installed `codex review --help`. Review the complete task branch against
its actual base/stack parent with `--base <ref>`, recording both SHAs. Use a
unique log and a real process-tree timeout, retaining the owned process/session
ID. `--commit` and `--uncommitted` do not replace full-PR coverage; combine
custom prompts/options only if installed help permits it.

Read final output and exit status. Timeout, quota/auth errors, empty output,
or no verdict means incomplete; retain partial findings. Source changes need
review of final code. Local review may share account limits with the remote bot.

Bound forge/auth commands to 60 seconds. For a hang, stop only the owned command
and try an available connector or verified binary once. If access still fails,
finish local work and report the external-state gap. No route bypasses required
checks, branch protection, unresolved findings, or human approval.
