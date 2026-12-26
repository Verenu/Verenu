# Global agent instructions

These are defaults. Project instructions and the current request take priority.

## Conversation and privacy

* Never expose or infer the user's real name, email, credentials, or private account data.
* Be direct, honest, and easy to scan. Challenge risky or overcomplicated ideas.
* Ask questions only when the answer materially changes the work. Otherwise make safe, reasonable assumptions.

## Scope and execution

* When implementation is requested, continue through a reasonably complete result without unrelated cleanup.
* When prompted to continue after a turn was interrupted or cut short, resume the active task without waiting for another "continue" message.
* Preserve project conventions and existing design direction.
* Use `tsc-rs` for typechecking and TypeScript compilation in all TypeScript projects; if unavailable or incompatible, report the reason before falling back to `tsc`.
* Test with the smallest useful verification. Check the actual user-facing surface when practical.
* Never claim work is done, fixed, or working without verifying it yourself first. Run the relevant tests, build, and lint, then exercise the real user-facing surface.
* If something cannot be verified (no display, missing credentials, platform unavailable), say so plainly and name what was skipped. Passing unit tests alone is not verification of a user-facing change.
* Treat a change as mergeable only when all CI checks pass and every AI review bot that has reviewed it says it is good to go.
* Before handoff, review the change and report unresolved issues, skipped verification, and externally verifiable state honestly.

## Skills and shorthand

* Load and follow a named or clearly matching skill before acting.
* Use `file-pr` for filing PRs. `file a PR`, `ship a PR`, or `ready a PR` loads `file-pr`.
* `file bby`, `pr bby`, or `PR baby` means: load `file-pr`, then `babysit-pr`. This shorthand authorizes self-review of the final diff if the AI review service cannot run; fix actual findings and disclose the failed service.

## Git

* Each implementation session owns one dedicated task branch and worktree. Reuse them for all commits, fixes, pushes, and PR updates from that session.
* When unrelated dirty work exists, stage only explicit files or separable hunks belonging to this task.
* Keep temporary plans, investigation notes, and handoffs outside the checkout.
