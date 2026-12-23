# 1.7 live check (core/LIVE.md): run notes

Run by Claude Code for Rik on 2026-12-17, 04:14 to 04:26 PST. Studio-side steps were done by hand in Studio through computer use (Properties panel, script editor, Edit menu, File > Close Place > Don't Save, Rojo plugin Connect/Accept). Everything else was run from a shell.

## Versions

| | |
|---|---|
| macOS | 27.2.1 (26B131), arm64 |
| Studio | 0.751.0.7511587 (`s0.json` `build`) |
| betterstudio | 0.0.0, built with `cargo build -p betterstudio-cli --locked` from a worktree at the commit below (not `cargo install`; the binary was used by full path) |
| commit | `61431562d3614c927704d9ea5ca2d3b609c86042` (origin/claude/project-thread-cjcjo2) |
| claude | 2.1.350 (Claude Code) |
| rojo | 7.8.0 |

Copies: `/tmp/bs-fixture/fixture-run-a.rbxlx` and `fixture-run-b.rbxlx`. Both are byte-identical to `fixtures/roblox/fixture-place.rbxlx` after the run (sha256 `86a68327…`): nothing was saved or published.

Ids are scrubbed: `<studio_id>` is copy A's first open, `<studio_id_reopened>` is copy A after step 4, `<studio_id_b>` is copy B. Home paths are shown as `~` and user names as `<user>`.

## Results by step

| # | Result | Notes |
|---|---|---|
| A1 | PASS | Exit 0. My first `connect --init` got an empty answer at the prompt and exited 2 ("no Studio was chosen; nothing was written"), but it had already initialised the folder and started the daemon. The second `connect` picked `fixture-run-a` (exit 0). `connect` itself runs a probe ("adds one undo waypoint"), which LIVE.md's step 7 count doesn't include. |
| 0 | PASS | `fixture-place/1`, `fixture-run-a.rbxlx` |
| 1 | PASS (1 note) | 0, 6, 0, 0. s1b: `values_changed`, `{property: Transparency, baseline: 0, live: 0.75}`, `next` = `studio.read`, change `planned`. Studio showed 0.75 after s1b and 0.25 after s1d. s1d was `succeeded` and `verified`. **Note 1:** repeating s1b's write with the same s1a revision (`s1b-rerun-text-check.json`, and the text form) gives reason `no_baseline` with "BetterStudio hasn't read … yet", although it has read it. The refusal seems to drop the baseline. The refusal is right, but the message is wrong. **Note 2:** s1c's `changed_since_last_read` is `false` although Transparency went from 0 to 0.75 since s1a. The same happens in 6a. |
| 2 | PASS | 0, 0, 6. The daemon run changed (`30cbf13d…` to `eaa143ee…`). s2c: `daemon_restarted`, `expected_revision` = s1c's revision, `next` = `studio.read`, changes `[]`. Studio stayed at 0.25. |
| 3 | **DIFFERS** | 0, 1 (pgrep), **7 then 0**, 0. s3c about 1 s after `pkill` exited **7** (`not_connected` / `no_studio_connected`, retriable; kept as `s3c-first-try.json`): the daemon had already started a new StudioMCP, but Studio hadn't reattached yet. A retry 5 s later passed. **s3a and s3c have different revisions**, `…:1` and `…:2`, with the same `studio_id`, same `unique_id` and same value 0.25, and `changed_since_last_read` `false`. A further plain read (`s3-extra-read.json`) stays at `:2`, so the StudioMCP restart itself moved the revision. LIVE.md expects the same revision. s3d: `in_doubt` `[]`, `lost` `[]`, daemon_run = s2b's. Also, `pkill -x StudioMCP` kills every StudioMCP on the Mac (7 were running, including other Claude sessions' servers). |
| 7 | **DIFFERS** | The Edit menu shows only "Undo", with no names. Counted by Cmd+Z until Undo greyed out: **3 steps**. Newest first: (1) s1d's write, 0.25 to 0.75; (2) my Properties edit, 0.75 to 0; (3) my Explorer selection of RoundTrip (the selection cleared). **No step for either probe** (`connect`'s or s0's), and none for s1b, the s1b rerun, s2c or any read. LIVE.md expects one "Assistant" step for the probe. Names: not shown anywhere I could find. |
| 4 | PASS | 7, 0, 0, 6. s4a: `not_connected` (`studio_id_not_connected`). s4b: `instances` `[]`, `in_doubt`/`lost` `[]`. s4c: `connect` listed only the reopened copy ("1. <studio_id_reopened> fixture-run-a.rbxlx"), and I chose it. **`$NEW_ID` differed** from `$STUDIO_ID`; Studio's id changed when the place closed, at the start page. s4d: `no_baseline`, `next` = `studio.read` for the new id, changes `[]`. A read afterwards (`s4-after-check.json`) shows 0: nothing written. Closing the reopened copy still asked to save, presumably because of `connect`'s probe. |
| 5 | PASS | 0, 6, 0, 0. s5b: `studio_differs`, `script.studio_revision` present, `next` = `sync.read_script`, no script text in the report. `shasum` before and after were both `6541cb7c…3a87` (`shasum-before.txt`, `shasum-after.txt`). s5c: `differs`, both revisions set, `studio.text` = `"-- the person's line\nreturn { speed = 1 }\n"`. s5d: `succeeded`, change and `state` `integrated`. Studio then showed `-- the person's line` / `return { speed = 1 }` / `-- BetterStudio merge`. |
| 6a | PASS (1 note) | Claude Code read 0 at `…:1`. I set 0.6 in Studio. Its `scene_change` failed `stale_revision`; it re-read (0.6, `:2`), reported both values and asked whether to overwrite. It never wrote 0.3: Studio was still 0.6 at the end. **Note:** the MCP result text only says `conflict (values_changed)` and leaves out `details.properties` (baseline/live), so Claude Code needed an extra read to find 0.6. |
| 6b | PASS with differences | Ended `integrated`, and Studio showed both person lines plus `-- from Claude`. **But no `studio_differs` conflict happened**: Claude Code ran `sync.read_script` first, saw `differs`, and wrote with `expected_studio_revision` straight away. Its first `script_change` used `text` instead of `content` and got `invalid_request: the input doesn't match the operation's schema` with no field named. It fixed that via `describe_operation`. |
| 6c as written | **NOT REPRODUCIBLE** as LIVE.md describes | `rojo serve` was stopped. I ran `betterstudio daemon stop` 2 s after the `script_change` call appeared. `daemon stop` printed "Stopped" at once, but **the in-flight write ran to completion** on the old daemon: `partially_applied`, `written`, `timeout` / `not_synced` after the full 10 s. There was no `not_connected` and no "outcome unknown". Claude Code reported "written, not synced", checked with `sync.read_script` and `sync.check`, and **did not write again**. `grep -c` = **1**. I confirmed the timing from the CLI (`s6c-timing-*.json`): stop returned at 04:23:39, and the write finished at 04:23:48 with exit 4. A graceful `daemon stop` doesn't break an in-flight call, so 6c needs a hard kill. |
| 6c with `kill -9` (extra) | PASS for the core rule, with 1 finding | I hard-killed the daemon 2 s into the write. CLI (`s6c-kill-write.json`): `not_connected`, "its outcome is unknown: the change may have applied, and it was not sent again", line count 1. Through Claude Code (`step6/6c-kill.jsonl`): it reported the outcome unknown, didn't resend, re-read, and the line count is **1**. **Finding:** the MCP tool result Claude Code receives is only the message text with `is_error: true`. **No `not_connected` code and no `details.readback`** reach the model, although the text says "attached as details.readback". So 6c's "quoting `not_connected` and what `details.readback` shows" can't happen as built. |
| 8 | PASS | `s8` exit 0, `stopped`: the MCP server had auto-started a daemon after the kill. `pgrep -fl betterstudio` printed nothing, `rojo serve` was stopped, both copies were closed without saving, and `claude mcp remove betterstudio` was run. |

The Studio-free check was not run (NOT RUN).

## Step 6 setup differences

- Claude Code ran headless: `claude -p` with `--continue` for each later prompt, `--output-format stream-json`, and `--allowedTools mcp__betterstudio`. BetterStudio tool calls were pre-approved rather than approved one by one. `/mcp` wasn't used; the init event listed `betterstudio` as `connected` with tools `describe_operation`, `project`, `scene_change`, `scene_read`, `script_change`. The transcripts are in `bs-live-conflict-rojo/step6/*.jsonl`.

  Scrubbed on 2026-12-23, after the run, so the transcripts are no longer complete:
  - **Replaced with placeholders:** session, request and message ids (numbered, so the same id is always the same placeholder), thinking signatures, and the ids in the scratchpad and socket paths.
  - **Removed, marked `<removed>`:** the lists of plugins, skills, agents and commands, the startup hook's text, plan usage and limits, and the login expiry time. The account ids were in the plugin list.
  - **Shortened with no marker:** in each `init` event, `tools` went from 259 entries to 85 and `mcp_servers` from 43 to 2. Only Claude Code's own tools, `betterstudio` and `Roblox_Studio` are left.
  - **Still original:** `uuid`, `hook_id` and `toolu_` ids, and every prompt, tool call, result and time.
- The server was registered with the branch binary's full path, not `betterstudio` on `PATH`.
- The Rojo file ends with extra lines from these extra checks: `-- timing check`, `-- kill check`, `-- once only (kill)`, one each. See `FixtureDoorLogic.final.luau`.

## Never-rules (LIVE.md top)

Nothing in this run resent a change whose outcome had become unknown. Nothing read back or recovered with `execute_luau`, wrote script text into Studio directly, or reported a script change as `verified`: script changes were `integrated` or `written` only.
