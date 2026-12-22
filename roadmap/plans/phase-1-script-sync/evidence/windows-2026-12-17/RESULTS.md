# 1.6 live run on Windows

Run on 2026-12-17 on Tay's PC, following [`adapters/filesystem/LIVE.md`](../../../../../adapters/filesystem/LIVE.md). Tay posted the results on 2026-12-18 in three comments on [PR 16](https://github.com/rbrusilovski/BetterStudio/pull/16#issuecomment-7829641126), after it had merged. This page condenses them.

**Every step passed or did what the page expects.** No result said `verified`, and the run found no BetterStudio bug.

| What | Value |
|---|---|
| Commit | `66e99e8` (`main` with PR 16 merged) |
| Windows | Windows 10 22H2, build 19045.6466 |
| Studio | 0.750.0.7502041 |
| Claude Code | 2.1.334 |
| Rojo | 7.7.1, with plugin 7.7.1 |
| Shell | Git Bash |

**What it doesn't cover:** Studio 0.751, which changed the tool that reads scripts back, and everything merged after `66e99e8`. Script readback on 0.751 passed on macOS on 2026-12-21 ([evidence](../../../phase-1-studio-adapter/evidence/macos-2026-12-21/README.md)).

The `.json` and `.txt` files beside this page are the run's own outputs. Studio ids are replaced by `<studio_id>`. Six small files were left out: they held only Studio ids, the user name and home paths, or were notes repeated below. The screenshots and full Claude Code transcripts are in Tay's local copy.

## Part A: Script Sync (`bs-live-sync/`)

| Step | Result | What happened |
|---|---|---|
| A1, connect | PASS, with a difference | There was no terminal to ask in, so `connect --init` set the folder up, listed the one Studio and exited 2. `connect --studio <id>` then exited 0. |
| 0, fixture check | PASS | `fixture-place/1`, `fixture-run-a.rbxlx` |
| A2, turn on Script Sync | PASS | No Keep Studio / Keep Disk dialog. The three expected files appeared. |
| A3, map the folder | PASS | No warnings |
| 1, `sync status` | PASS | Three files with revisions, `untracked`, no `last_state` |
| 2, `sync.check` | PASS | Two `integrated`; UnitTestRunner `synced`, reason `disabled` |
| 3, write | PASS | Exit 0, `readback`, `integrated`, in about 1 s. The new line was in Studio's editor. |
| 4, write over a Studio edit | PASS | Exit 6, `stale_revision`. The file was unchanged. |
| 5a to 5c, write with sync off | PASS | Exit 4 after 10 s: `partially_applied`, `timeout`, `written` / `not_synced_yet` |
| 5d and 5e, sync back on | PASS | After **Keep Disk version**, `integrated` |
| 6, Claude Code | PASS | Three prompts, below |
| Q1, CRLF file | PASS | `integrated`. Script Sync left the file's CRLF line endings alone. |
| Q2, empty script | PASS | `integrated` both times, so the fix made after the macOS run holds. |
| Q3, path case | Answered | Studio matches paths case-insensitively. |
| 7a, Undo once | As on macOS | It removed `LiveEmpty`, and Script Sync deleted its file. |
| 7b and 7c, clean-up | PASS | Closed without saving; the daemon stopped with exit 0. |

**Claude Code (step 6)** ran without its interactive screen (`claude -p`), with only BetterStudio's tools approved in advance. Its start-up message listed the server as connected, with its five tools.

1. Asked to check script sync, it made one `sync.check` call and reported the three states correctly.
2. Asked to change the error message in `FixtureDoorLogic.openCFrame`, it wrote through `script_change` with the revision from a fresh check, and reported `integrated`. It also used Claude Code's own `Read` and `Grep`, but edited no file directly. Studio showed the new message.
3. Asked why UnitTestRunner isn't integrated, it answered that the script is disabled in Studio.

## Part B: Rojo (`bs-live-rojo/`)

| Step | Result | What happened |
|---|---|---|
| Fixture check | PASS | `fixture-place/1`, `fixture-run-b.rbxlx`, run before Rojo connected |
| R1, `sync status` | PASS | Rojo's project file was found, with both files |
| R2, `sync.check` | PASS | Both `integrated` |
| R3, write | PASS | Exit 0, `readback`, `integrated`, in under a second |
| R4, write with Rojo stopped | PASS | Exit 4 after 11 s: `partially_applied`, `timeout`, `written` |
| R5, clean-up | PASS | Closed without saving; the daemon stopped with exit 0. |

## Differences from the page

- Tay's agent (Claude Code) ran the commands and drove Studio. Tay chose the folder in step A2 by hand, because the agent's safety guard wouldn't type into the folder picker.
- The places were opened with Studio MCP's `open_place`, not from the File menu.
- `rojo serve` was stopped by ending its background task, not with Ctrl+C.

## Seen on Windows

- Script Sync wrote the fixture's scripts with LF line endings.
- As on macOS, Script Sync saved the Studio edit in step 4 without a newline at the end.
- The Edit menu says only "Undo", without naming the step, as on macOS.
