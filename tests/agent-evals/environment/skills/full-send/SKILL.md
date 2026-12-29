---
name: full-send
description: 'Use when the user explicitly asks to "full send" a change through verification, review, PR monitoring, and merge. Discussing or installing this skill grants no merge permission. Use full-stop when the user wants the PR left unmerged.'
---

# Full send

If the user triggered this, it's because they are not watching this thread, and
they want you to complete the work end-to-end autonomously. Your updates and
your final message go unread until long after you stop. You own the work from
its current state to a merged PR.

If the user did not explicitly request "full send" in some clear way, do not
assume full autonomy. If they did, everything below applies.
Installing, editing, or discussing this skill does not invoke its workflow.
An explicit `full-stop` instruction overrides its merge permission.

Use `pstack-runtime` and `t3-workflow` for delegation, task-owned worktrees,
PR linking, and parent-owned watching. Keep the PR's actual base or stack parent.

The user grants you permission to:

- Merge the PR once the merge gate passes.
- Force-push the PR's own branch with `--force-with-lease` after a rebase,
  tied to the remote head observed before rebasing.

## Steps

1. **Finish the change.** Complete the goal from the user's request with the
   smallest change that works. Fix the case that happened, not every case
   that could. Reuse the task's dedicated branch/worktree. If none is assigned,
   establish one before editing; do not work directly on the default branch.
2. **Prove it.** Get proof for every change you made. See "Proof".
3. **Get feedback.** Use the `terra-loop` skill to verify changes.
4. **File the PR** with the `file-pr` skill. Rebase onto its latest intended
   base first. Add one short line to the description that says how you proved
   the change.
5. **Babysit the PR** with the `babysit-pr` skill. Fix real findings and CI
   failures. Get proof for each fix before you push it.
6. **Merge** when the merge gate passes.
7. **Report** in your final message: the PR link, the merge commit, your proof,
   and each decision you made for the user.

Stay active from step 1 to step 7. If you end your turn while checks or bots are
pending, the work stops, because nobody will prompt you again. Wait with the
watcher from `babysit-pr`, so something wakes you when the PR changes. In T3
Code that is `watch_pull_request`. If you stop before the merge, call
`unwatch_pull_request` first.

## Proof

Proof is evidence you observed yourself in this session: command output, a
reproduction, a screenshot. Use the most direct proof the change allows:

- Reproduce the original failure, apply the fix, then watch the same
  reproduction pass.
- Run the checks that the repo's CI runs (typecheck, lint, tests).
- Add one focused test that fails without the fix, when the behavior has none
  and the repo has a test setup.
- For UI and runtime behavior, run the app and look at the change. Green mocked
  tests do not prove that the user experience works. For UI changes, inspect
  before/after screenshots and embed them in the PR as `upload-file` describes.

When you cannot find a way to prove a change, you do not have full confidence.
Ask the user.

## Merge gate

Full confidence means all of these are true on the latest commit:

- Your proof covers every change in the diff.
- All CI checks pass, following the user's stricter readiness rules.
- Review bots have finished, and each finding is fixed or dismissed with a
  written reason.
- Every AI bot that reviewed the change approves the current code, or the
  user's existing rules explicitly authorize a completed replacement review.
  Full send alone grants no self-review exception.
- No human review still requests changes.
- The branch is up to date with its actual base, and GitHub reports it as
  mergeable.

Merge with the method the repo uses. Check the allowed methods and recent merged
PRs. If the repo uses a merge queue or auto-merge, stay until GitHub reports the
PR as merged. Merge through branch protection as configured. Never use `--admin`
or other bypasses. Required bot checks and human approval remain mandatory.
Immediately before merging, fetch the base and re-read the live PR's head,
base, checks, reviews, and mergeability. If they changed, reassess and reverify
affected behavior before merging. Use `leaving-pr-comments` for authorized replies.

## Asking the user

A question in a normal message goes unseen, and the thread looks done. To ask
the user something, use the harness's question tool so the thread shows that
it is waiting: `AskUserQuestion` in Claude Code, `request_user_input` in Codex,
or the question tool your harness has. Put all the context in the question:
the PR link, what blocks you, and the options with your recommendation first.

Ask only when you cannot continue alone:

- You cannot prove the change.
- The merge gate cannot pass, and you cannot fix that yourself.
- The next step is outside the grant above: deleting data, touching production,
  changing things outside the repo, closing a PR, or force-pushing any other
  branch.
- The goal is ambiguous in a way that changes the result.
- Another PR makes this one obsolete.

Decide everything else yourself with sensible defaults, and list those decisions
in the report.

Use the available asynchronous question tool in Default mode when a
synchronous tool is unavailable. Unwatch before a blocked handoff.

If no question tool is available, or the tool returns no answer, take the safe
path: leave the PR open and unmerged, and start your final message with the
question.

Adapted from [t3dotgg/tstack](https://github.com/t3dotgg/tstack/tree/6efae364201abc9d9f07443e9caa461f42e51090/skills/full-send). See [LICENSE](LICENSE).
