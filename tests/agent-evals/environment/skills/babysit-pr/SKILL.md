---
name: babysit-pr
description: Use when the user asks to babysit, triage, monitor, watch, review, or keep a pull request green, including PR bby, PR baby, and re AI review.
---

# Babysit a pull request

For BBY shorthand, follow the delegation and self-review authorization in
global instructions. Babysitting does not authorize merging.

## Fix and review

1. Inspect the pushed head/base, conflicts, checks, reviews, and open threads.
   Confirm findings against code; fix in-scope issues, verify, and push.
2. Reply to declined findings with technical reasoning. Resolve addressed
   threads through the forge's resolve operation; a reply does not resolve them.
   Use `leaving-pr-comments` and confirm the response posted successfully before
   resolving its thread. Read repository-specific bot rules when findings cite them.
3. Use a working route from [review routes](references/review-routes.md).
   Record base/head, request or process ID, deadline, verdict, and findings.
   Review the full diff; after fixes, review changed final code at the new head.
4. Read failure logs. Fix regressions and blocking base drift; distinguish
   infrastructure/base failures from task regressions without calling red CI green.

Keep review tied to the latest push, but carry older unresolved findings forward
until the current code resolves them. Verify each finding instead of accepting its
severity label. Fix real bugs in the intended behavior. Decline unrelated tests,
guards, compatibility, and minor performance work with evidence and list useful
follow-ups. Prefer a smaller fix over another helper, lock, cache, or option.

## Bound failures

- Limit route discovery to two minutes. Correct one actionable invocation error,
  then fall back on quota, auth, outage, timeout, or terminal failure.
- Give each review a real 15-minute timeout, or the project's shorter deadline.
  Keep waits within 60 seconds. At five minutes without child progress, inspect
  once; at the deadline, stop the owned review and confirm it stopped before takeover.
- Retain partial findings and prior rejection reasons across routes and rounds.
  Reuse completed current-head reviews; unchanged watcher events need no new round.
- Prefer independent review. If all routes fail, use self-review only when the
  task authorizes it, disclose the failed service, and verify every confirmed fix.
  Otherwise finish available work and report the precise review gap.

## Watch and finish

In T3, use `t3-workflow` for PR linking, parent-owned watching, and safe yields.
Without its watcher, use one bounded forge watcher with backoff and rate-limit handling.
Use one watcher per PR. When an event needs no action, resume watching without a
filler status message. Unwatch before handing off or asking a blocking question.

If GraphQL quota is exhausted, inspect `gh api rate_limit`. REST has a separate
limit; read the PR with `gh api repos/<owner>/<repo>/pulls/<n>` and checks with
`gh api repos/<owner>/<repo>/commits/<sha>/check-runs`. Check status contexts too
when the repository uses them. A rate-limited watcher is not a reason to restart
it in a tight loop.

Before calling the PR ready or performing an authorized merge, fetch its actual
base or stack parent and re-read the live head, checks, reviews, and mergeability.
The T3 watcher reports conflicts, so also inspect whether the branch is BEHIND.
Inspect base commits since the last green run for changes touching this PR's
files. Rebase and rerun affected verification and CI when that makes proof stale.
Never merge while BEHIND or DIRTY. If another PR supersedes this one, report the
evidence and ask before closing it unless closure is already authorized.

Ready requires the latest pushed head, no blocking conflicts/base drift,
passing CI under the user's readiness rules, current-code approval from every reviewing AI bot or a
completed explicitly authorized replacement review, no unresolved findings or
addressed threads, and the task's verification evidence. Identify optional skips.
Replacement review does not satisfy a failed/missing required bot check or human
approval. Report those blockers; `MERGEABLE` alone only means no Git conflicts.

Report the PR URL, verified head, review rounds, fixes/declines, check and review
state, exceptions, and remaining gaps. Stop when ready for a monitoring-only task,
or after an authorized merge/closure. Pending watching is continued work.

Selected guidance adapted from [t3dotgg/tstack](https://github.com/t3dotgg/tstack/tree/6efae364201abc9d9f07443e9caa461f42e51090/skills/babysit-pr). See [LICENSE](LICENSE).
