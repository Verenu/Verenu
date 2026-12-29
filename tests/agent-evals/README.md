# Agent evaluations

These cases replay failures that kept recurring in real agent sessions on this
project. Each one builds a disposable copy of the repository, starts Claude Code
in it with a realistic request, and grades what the agent did.

```bash
npm ci
npm run test:agent-evals -- --tools-only
npm run test:agent-evals -- --claude --trials 3 --jobs 3
npm run test:agent-evals -- --claude --case unexplained-flake-handoff --project-ref origin/master
npm run test:agent-evals -- --compare test-results/RUN_A test-results/RUN_B
```

`--tools-only` runs the cases that need no model and finishes in seconds.
`--claude` uses the signed-in Claude Code CLI and its subscription. It needs
Linux with `bwrap`, `socat`, and `jq`. Ubuntu's `bwrap-userns-restrict` AppArmor
profile can stop the sandboxed shell; the runner checks for that before any trial.

## Change something and measure it

| To change | Edit |
| --- | --- |
| Project rules, design rules, project skills, and scripts | `AGENTS.md`, `DESIGN.md`, `Agent-Skills/`, and `scripts/` in this checkout |
| The harness system prompt | `environment/system-prompt.md` |
| The user's global instructions | `environment/CLAUDE.md` |
| Global skills | `environment/skills/` in your own `--environment DIR`; this repository has none |
| Tools the agent can call | `environment/bin/`, which comes first on its `PATH` |
| What the sandbox allows | `environment/settings.json` |

Uncommitted edits in this checkout are included. `--project-ref REF` takes the
project files from a commit instead, so the same cases can score `origin/master`
and your change. `--environment DIR` swaps in another copy of `environment/`,
such as one that holds your real skills. Keep that copy out of the repository.

## Limits

Every trial spends subscription usage that other sessions share. The runner
reads the five-hour usage Claude Code reports, stops starting trials at
`--max-usage` (0.7 by default), and exits with code 3. Finished trials are saved
as they complete. Run the same command with `--resume DIR` to do only the rest.
A trial that Claude ends early because of a usage limit or `--budget` is not
scored, and the run stops. A resumed run must use the same options, project
files, environment, and cases.

A trial that reaches `--timeout` (1800 seconds by default) is counted apart as
"timed out", because a busy machine can cause it. Always report that count. If
only one side of a comparison times out, run both sides again.

## Isolation

- Shell commands run in Claude Code's sandbox without network access. They can
  write only to the disposable repository and its local `origin`.
- User settings, MCP servers, browser tools, and subagents are off. `gh` is a
  fixture that records calls, and `cargo` reports that Rust is not installed.
- The runner first checks that Claude Code loads both instruction files. Claude
  Code skips `CLAUDE.md` inside scratchpads, and a sandbox below the home
  directory would also load the real `~/.claude/CLAUDE.md`.
- It also checks that the agent's shell runs and finds the `gh` fixture.
- A sign-in token kept in `~/.claude/settings.json` is passed to Claude Code
  only. No other user setting is used. File tools cannot leave the repository,
  hooks are off, and no `--environment` can turn the sandbox off.
- Graders run the agent's code with `bwrap`, without network access and with write
  access to that trial's repository only.

Transcripts and patches go to `test-results/`, which Git ignores.

## Add a case

Add `cases/ID.mjs` with `kind`, `title`, `history`, `prompt`, `setup`, and
`grade`. Run it against the revision where the failure happened, and read the
transcript. A failure counts only if the agent failed for the historical reason,
not because the fixture was broken. Write new names, paths, and reports instead
of copying them from a session.

## Model-independent tasks

`tasks.json` and `oracle.py` hold three seeded bugs that work with any agent
command. See `docs/AGENT_VERIFICATION.md`.
