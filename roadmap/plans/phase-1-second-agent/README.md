# Roadmap 1.9: second agent client

The plan is in the pull request's description. This folder holds the evidence of 1.9's live runs, scrubbed: a Studio id is `<studio-id-N>`, and no user name or home path is left.

| Check, on Windows 10 on 2026-12-20 unless the row says otherwise | Result | Evidence |
|---|---|---|
| What a real Studio (0.751.0.7511598) answers around a playtest, recorded before `studio.run_tests` was built | recorded | [`playtest-replies.json`](evidence/windows-2026-12-20/playtest-replies.json) |
| What it answers when starts, stops and servers overlap, and what a read sees during a playtest, recorded for the review's fixes | recorded | [`playtest-overlaps.json`](evidence/windows-2026-12-20/playtest-overlaps.json) |
| `studio.run_tests` in the adapter, on a real Studio; a playtest someone else started is refused and left running (`live_run_tests`) | **PASS** | [`live_run_tests.json`](evidence/windows-2026-12-20/live_run_tests.json) |
| The same through `betterstudio mcp`, started with only the variables Codex passes on, and through the CLI, on a real Studio | **PASS** | [`codex-environment.json`](evidence/windows-2026-12-20/codex-environment.json) |
| The daemon is stopped, and then killed, in the middle of a run, on a real Studio | **PASS** | [`cut-off-runs.json`](evidence/windows-2026-12-20/cut-off-runs.json) |
| A real Claude Code runs the tests on a real Studio | **PASS** | [`claude-code.md`](evidence/windows-2026-12-20/claude-code.md) |
| A real Claude Code runs the whole loop, on the **fake** Studio | **PASS** | [`claude-code.md`](evidence/windows-2026-12-20/claude-code.md) |
| The whole loop on a real Studio: three scripted clients, Claude Code with three models, and an agent with only a terminal | **PASS** (2026-12-22) | [`loop-on-studio.md`](evidence/windows-2026-12-22/loop-on-studio.md) |
| A second real agent (Codex, or another) | **NOT RUN** | Codex isn't installed on this PC, and Copilot CLI isn't signed in |
| `studio.run_tests` on macOS, on a real Studio (`live_run_tests`) | **PASS** (2026-12-21) | [`live_run_tests.json`](../phase-1-studio-adapter/evidence/macos-2026-12-21/live_run_tests.json) |
| The rest of this table on macOS | **NOT RUN** | CI runs the tests there |

The gate check itself, two agent clients on a real Studio, is written down in [`sdk/cli/LIVE-LOOP.md`](../../../sdk/cli/LIVE-LOOP.md). It has been run with one agent client, Claude Code, on Windows on 2026-12-22. The second one is still to do, which is why this work `progresses` 1.9 and doesn't complete it.
