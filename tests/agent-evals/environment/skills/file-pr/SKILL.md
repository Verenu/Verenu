---
name: file-pr
description: Use when the user asks to create, open, file, ship, or ready a pull request.
---

# File a pull request

1. Reuse the task branch/worktree and verify its base or stack parent. Inspect
   the diff and run focused verification against the task's own changes.
2. Use ordinary Git in isolated worktrees. Stage/commit only owned files or
   separable hunks.
3. Update the branch's existing PR, or create one with the normal forge workflow.
4. Follow the repository template. Describe the problem, resulting behavior,
   verification, and gaps. For UI work, embed before/after screenshots
   with `gh pr create --attach`, checked as `upload-file` describes.
5. Inspect the actual PR's title, rendered body, diff, base, and pushed head.
   Refresh stale descriptions when scope changes and report check/review state.

In T3, use `t3-workflow` to link every task PR immediately and reconcile links
before handoff. Append the clickable PR URL to subsequent PR-workflow messages
until merged, including each active stack layer.

For filing plus babysitting, continue into `babysit-pr` immediately. BBY's
delegation default and self-review exception live in global instructions;
`t3-workflow` owns the delegation handoff. PR creation alone is not completion.

## Write for the reviewer

Follow the repository's title conventions and recent merged examples. Lead the
title with the result when supported by evidence. For example, "Fix ignored
new-worktree preference" tells a reviewer more than "Remove contextual options".
Never invent a performance number to make a title stronger.

Open the description with the user's problem and resulting behavior. Explain
the implementation only where it helps review. For example, "Starting a thread
from a worktree ignored my new-worktree preference. New threads now use that
preference." Avoid leading with a list of deleted helpers and changed files.

End with the verified public model name and harness, including subagent models
that wrote changes. If identity is unavailable, name the harness without guessing.
Inspect the title, body, quotes, and attachments for private details before posting.
Use a non-draft PR so review bots run, unless the user or repository wants a draft.

## Forge failures and comments

If `gh pr create` fails because GraphQL quota is exhausted, REST has a separate
limit. Check whether the PR was created before retrying. Use a body file:

```bash
gh api repos/<owner>/<repo>/pulls -f title="<title>" -f head="<head>" -f base="<base>" -F body=@<body-file>
```

An error from this route remains a failure; inspect it before another attempt.
Post follow-up comments only when they serve the authorized task. Use
`leaving-pr-comments` for comments and replies, not PR descriptions.

Selected guidance adapted from [t3dotgg/tstack](https://github.com/t3dotgg/tstack/tree/6efae364201abc9d9f07443e9caa461f42e51090/skills/file-pr). See [LICENSE](LICENSE).
