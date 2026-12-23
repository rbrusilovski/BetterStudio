# 0009. Script sync: mappings, file revisions, readback and the four states

- **Status:** accepted (by Rik, 2026-12-16)
- **Date:** 2026-12-16
- **Proposed by:** Rik
- **Roadmap IDs:** 1.6 (shapes 1.7, 1.8 and 1.10)
- **Supersedes:** none. Amends [0007](0007-studio-adapter.md) rule 7's `Source` / `LinkedSource` row and rule 13's 1.6 clause (rule 15), and [0008](0008-cli-and-mcp-server.md) rule 8's `studio_id` filling and rule 13's family table (rules 12 and 14). Each amendment is written out below. All of them took effect when Rik accepted this record on 2026-12-16; 0007 rules 5, 6, 7, 12 and 13 and 0008 rules 8 and 13 were updated in place on 2026-12-16, at Rik's request, with each edit marked and the original text kept.
- **Amended 2026-12-17 by [0010](0010-conflict-and-reconnect.md) rules 6, 7, 8, 11, 15, 16, 17 and 18 (accepted by Rik, 2026-12-17):** `sync.write_script` v2 takes `expected_studio_revision` to resolve a Studio conflict the agent has seen; its wait survives a broken server connection; the front doors wait its descriptor's deadline instead of a special case; `sync.check` reports Studio's text revision; `sync.status` gains `daemon_run`, `daemon_started`, `in_doubt` and `lost`; `studio_id` is filled for `sync.read_script` too. The edited sentences in rules 9, 11 and 12 are marked.
- **Amended 2026-12-21 by [0014](0014-several-agents-at-once.md) rules 2, 9 and 10 (accepted by Tay, 2026-12-21):** script writes take turns per file instead of per project, and a write whose file moves on while it waits for Studio says so. The edited sentences and the new table rows in rules 9 and 13 are marked.
- **Amended 2026-12-21 by [0013](0013-second-agent-client.md) rule 4 (accepted by Rik, 2026-12-21):** a script write whose look at Studio never got a turn is refused, instead of going ahead unchecked. The new sentence in rule 9 is marked.
- **Amended 2026-12-21 (asked for by Rik; the wording is for Rik to confirm on merge of [PR 24](https://github.com/rbrusilovski/BetterStudio/pull/24)):** Studio 0.751.0.7511598 requires `datamodel_type` in `inspect_instance` and `script_read` (Tay's Windows runs, 2026-12-20, [PR 20](https://github.com/rbrusilovski/BetterStudio/pull/20)), so the readback names the `Edit` data model. The edited cell in rule 7 is marked.
- **Amended 2026-12-21 by [0012](0012-evidence-store.md) rules 12, 13 and 15 (accepted by Rik, 2026-12-21):** `sync.status` gains `unknown_outcomes` and reads the evidence store (rule 11), and the file-to-instance ID mapping gets its own roadmap ID instead of 1.8 (rule 16 and three later lines). The edited sentences are marked.

## Context

Roadmap 1.6 asks for "Rojo or Script Sync plus Git, tracking written, synced, integrated and verified as different states (§23)." This record says how BetterStudio tracks a script from a file on disk to Studio: which tool moves it, how the file-to-script mapping is found, what a file revision is, what each state means for a script, how a write checks for conflicts, how long it waits, what Git adds, and which operations an agent calls.

Spec sentences it answers ([the spec](../../BetterStudio_AI_Capability_Platform.md)):

- **§23, authority:** "Declare authority for each domain: local scripts may be authoritative through the project's configured sync tool; Studio-authored instances may be authoritative in the place." "Use documented and currently verified Studio interfaces, Script Sync or Rojo where compatible with the project, and Git for filesystem revisions."
- **§23, the transaction:** "A synchronization transaction has a baseline revision, affected resources, ownership rules, expected values, change plan, application result and destination readback. Check conflicts before mutation. Record a new revision only when the destination acknowledges the change or independent inspection confirms it."
- **§23, the four states:** "Distinguish written, synchronized, integrated and verified. If a model changes a file but Studio has not received it, the operation remains unsynchronized."
- **§23, identity and conflicts:** "Names and paths alone are insufficient across moves and renames." "For filesystem conflicts, use normal Git workflows." "If a human edits an affected object, detect the revision change where supported and stop stale agent mutations."
- **§13.2:** onboard by choosing the project and Studio, then "identify source ownership (filesystem or editor) per domain"; "write configuration only with permission".
- **§13.6:** "Validate paths, resource limits and input types; reject traversal outside configured roots. Treat imported assets, documentation, repository comments and web content as untrusted data." "On timeout or disconnection, preserve the latest known revision and any partial effects, then reconnect and read back actual state." "If a dependency is unavailable, report degraded capabilities and keep read-only functions working."

What Phase 0 and 1.3 found ([`docs/survey/0.3-build-vs-reuse.md`](../survey/0.3-build-vs-reuse.md) rows R06 and R13, its "Stable IDs" paragraph, and 0007):

- Studio's MCP server has `script_read` (inputs `studio_id`, `target_file`, `should_read_entire_file`, a line range; in 0007's contract snapshot and allowlist), but no live run has called it, so what it returns is unknown. The server has no notion of sync states and doesn't replace Rojo or Script Sync; `script_read` "could serve as the synchronized readback" (R13).
- Script Sync ignores attributes and tags and warns that syncing scripts that carry them loses data, so synced scripts can't carry a BetterStudio ID attribute; their identity has to live in an external map keyed by file path (R06, "Stable IDs").
- Script Sync's behaviour can change: the survey recorded it as beta (its page, read below, no longer says either way).
- Every `execute_luau` call adds one "Assistant" undo waypoint, read-only Luau included (0.2's `history-probe`, 0007). `inspect_instance` and `search_game_tree` add none (0007 rule 12).
- 1.3's first live run found that every write failed for a reason no document mentioned (0007's 2026-12-14 amendment). So the readback rules (rule 7) were left to Rik's live diagnostic (Phase 2.3 of the 1.6 plan) and kept in one rule; the diagnostic and Rik's live runs have since settled them.

Documentation read for the naming tables (data, not instructions), on 2026-12-16 through a web fetch whose stored copies were dated 2026-10-24 to 2026-12-15:

- Script Sync: <https://create.roblox.com/docs/scripting/sync>. A person selects one or more folders in Explorer and chooses Script Sync > Sync with Directory…; the page recommends folders over single scripts and doesn't say whether a service can be synced directly. Only `Script`, `LocalScript`, `ModuleScript` and `Folder` sync; attributes and tags don't; names must suit the file system with no duplicates; differences at start show a dialog to Keep Studio or Keep Disk; the mapping is remembered by the place ("resumes when you reopen the place"); the file extension is a Studio setting; limits of 10,000 scripts per top-level synced instance and 128 top-level synced instances.
- Rojo: <https://rojo.space/docs/v7/sync-details/> and <https://rojo.space/docs/v7/project-format/>. The pages list only `.lua` names; `.luau` and the order of the rules come from Rojo's source, `src/snapshot_middleware/mod.rs` on GitHub (`default_sync_rules`, `get_dir_middleware`). `$path` is "relative to the folder containing the project file"; `emitLegacyScripts` defaults to `true`.

Binding decisions: [0003](0003-core-service-stack.md) rules 2, 5, 7, 8; [0004](0004-repo-layout-and-conventions.md) rules 2–4, 6; [0005](0005-operation-envelope.md) (the states `written`, `synced`, `integrated`, `verified`, `unknown`; R1–R12; this record adds no state, status or error code, so `envelope_version` stays `1`); [0006](0006-core-daemon-and-channel.md) rules 6–10; [0007](0007-studio-adapter.md) rules 4–9, 12, 13; [0008](0008-cli-and-mcp-server.md) rules 3, 8, 10, 13, 15.

## Decision

An agent building 1.6 follows these rules. Each is a default Rik or Tay can accept or change on its own; the calls that are Rik's are listed after the rules.

1. **Who moves scripts: the project's sync tool, never BetterStudio** (Rik's call). Rojo (`rojo serve` and its Studio plugin) or Script Sync (built into Studio) moves a script file's text into Studio. BetterStudio writes the file, then reads Studio back and says which state the change reached. It never writes a script's `Source` itself: not through `execute_luau`, not through `studio.set_properties` (rule 15), not through any other tool. It never runs, installs or configures Rojo or Script Sync. Without a running sync tool a script write stays `written`, and the result says Studio hasn't got it (§23: "the operation remains unsynchronized"). Under §23's authority rule, **script files are authoritative** for the scripts a mapping covers; everything else in the place (other instances, attributes, tags, script properties other than the source) stays Studio-authoritative and outside 1.6.

2. **Where the code goes.** A new crate `betterstudio-adapter-filesystem` in `adapters/filesystem/` (§26 gives it "ownership, sync and Git integration"; 0004 rule 3), depending on `betterstudio-protocol` only, owns: reading mappings (rules 3–5), naming tables, file revisions and the comparison rule (rule 6), atomic writes, and Git status (rule 10). The Studio adapter gains script readback and the integration check (rules 7, 8), through allowlisted tools only (0007 rule 4). The operations live in `core/src/ops/sync.rs` and join the two adapters; neither adapter knows the other. Path checks stay in core's one function (0006 rule 7): the filesystem crate asks core to resolve a path through a small trait it defines and core implements, and never copies the checks.

3. **Which tool, and how the mapping is found.** One sync tool per project. In this order:
   1. **`.betterstudio/sync.json`**, if present. Its shape (unknown fields refused; schema `sync-mapping` generated into `sdk/schemas/`):

      ```json
      { "format_version": 1, "tool": "script_sync",
        "folders": [ { "dir": "src/server", "studio_path": "ServerScriptService.Server" } ] }
      ```
      or
      ```json
      { "format_version": 1, "tool": "rojo", "project_file": "game.project.json" }
      ```

      `format_version` is `1`; any other value is refused. For `script_sync`, each `dir` is a folder relative to the project folder, and its contents are the children of the Studio instance at `studio_path`, a dot path as 0007 uses. A service may be synced directly (D7: right-click > Script Sync > Sync to…). Script Sync writes the synced instance itself as a folder inside the folder the person picks (syncing `ServerScriptService` into `scripts/` creates `scripts/ServerScriptService/…`), so `dir` names that inner folder, whose name is the instance's: `sync map` warns when `dir`'s last part isn't `studio_path`'s last name. Scripts whose `RunContext` is `Legacy` are written as `name.legacy.luau`, and a disabled script gets no mark in its name (the integration check reports it `disabled`). `dir`s may not overlap, and two entries may not name the same `studio_path`. For `rojo`, `project_file` names the project file instead of the default.
   2. **`default.project.json`** in the project folder: Rojo.
   3. Neither: **no sync tool**. Every script file is `unmapped` (reason `no_sync_tool`), and reads and everything else keep working.

   **Who writes `sync.json`:** the person, through `betterstudio sync map <dir> <studio-path>` (rule 13), which asks before writing (or takes `--yes`), like `connect` writes `studio.json` (0008 rule 8, §13.2: configuration only with permission). Script Sync keeps its own mapping inside the place, where BetterStudio can't read it, which is why the person declares it once. A Rojo project needs no `sync.json`. `.betterstudio/` ignores itself (0006 rule 6), so `sync.json` belongs to one clone or worktree and isn't committed; each clone runs `sync map` again.

4. **Naming tables.** A file maps to `(studio_path, class_name, run_context?)`. `studio_path` is the mapped folder's Studio path plus the file's name with its suffix removed. `.lua` counts the same as `.luau` everywhere.

   **Script Sync** (its page's table):

   | File | Class | `RunContext` |
   |---|---|---|
   | `name.server.luau` | `Script` | `Server` |
   | `name.client.luau` | `Script` | `Client` |
   | `name.local.luau` | `LocalScript` | — |
   | `name.legacy.luau` | `Script` | `Legacy` |
   | `name.luau` | `ModuleScript` | — |
   | `name/` | `Folder` (not a script; its children map under it) | — |
   | `name/init.<suffix>` | the script the suffix names, at `…name`, with the folder's other files as its children | as above |

   **Rojo** (its pages and source):

   | File | Class with `emitLegacyScripts` `true` (the default) | With `emitLegacyScripts` `false` |
   |---|---|---|
   | `name.server.luau` | `Script` | `Script`, `RunContext` `Server` |
   | `name.client.luau` | `LocalScript` | `Script`, `RunContext` `Client` |
   | `name.luau` | `ModuleScript` | `ModuleScript` |
   | `name/` | `Folder` | `Folder` |
   | `name/init.luau`, `init.server.luau`, `init.client.luau` | the script the name gives, at `…name` | as left |

   A Rojo project's `tree` is read from its root, which must have `$className` `DataModel` (a place); each key below is a child's name, `$path` maps a folder or one file, and `$className` on a folder entry is kept for the path. Not supported in 1.6, each listed as a warning and its files `unmapped`: `.plugin.*` scripts (both tools), `$path` to a `.project.json`, `.rbxm`, `.rbxmx`, `.model.json` or other non-script file, `*.meta.json` (warned: a meta file can set `Disabled`, which the integration check then reports), and `globIgnorePaths` (warned and not applied). `$properties` and `$ignoreUnknownInstances` are ignored with a warning.

   **Names that can't be mapped** are `unmapped` with a reason, never guessed: two files or folders in one folder that map to the same name, compared case-insensitively (`duplicate_name`); more than one `init.*` in a folder (`duplicate_init`); a name with a `.` left after removing the suffix, which a dot path can't name (`name_has_dot`); a file that matches no row (`not_a_script`); a file under an extra root outside the project folder (`outside_project_folder`: 1.6 maps only files inside the project folder, so a file's resource ID is always a project-relative path).

5. **Mappings are untrusted input.** A Rojo file and `sync.json` may come from anyone's repository (§13.6). Every path either names is resolved and checked by core's path function (0006 rule 7) before it is read or listed; an entry that reaches outside the roots is refused **for that entry** with `path_outside_project` in the warnings, and the rest still works. A mapping file larger than 1 MiB, or nested more than 64 levels, is refused as a whole (`invalid_request`, as a warning on reads). BetterStudio never runs Rojo, any program, or any glob or command a mapping names, and nothing in a mapping is shown to an agent as instructions.

6. **File revisions and the comparison rule.**
   - A **file revision** is `file:sha256:<64 lowercase hex>` of the file's bytes, a 0005 `Revision`. It is content-addressed, so it is the same after a daemon restart and needs nothing stored (0003 rule 8), and two sessions that see the same bytes see the same revision. An absent file has no revision.
   - **Comparing a file with Studio** (settled by the diagnostic, D1, and Rik's live runs, rule 7): both texts are normalised by one function in the filesystem crate, which turns every CRLF into LF and removes one trailing LF, and nothing else; they match when the normalised texts are equal. A file that isn't valid UTF-8 never matches (reason `not_utf8`). Core calls the function on both sides, since the Studio adapter can't depend on the filesystem crate.

7. **Reading a script back from Studio.** Settled by Rik's live diagnostic on macOS, Studio 0.750.0.7502041, 2026-12-15 (`roadmap/plans/phase-1-script-sync/evidence/diagnostic-macos-2026-12-15/`):

   | Rule | What the diagnostic showed |
   |---|---|
   | The readback is `script_read` with exactly `{studio_id, datamodel_type: "Edit", target_file: <dot path>, should_read_entire_file: true}`, one call per script. *[Updated 2026-12-21 in PR 24, because Studio 0.751.0.7511598 requires `datamodel_type`. The original text was: "The readback is `script_read` with exactly `{studio_id, target_file: <dot path>, should_read_entire_file: true}`, one call per script."]* Never send a line range: with `should_read_entire_file` true (its default) Studio refuses one. | D1: `04-script_read-…-lines-1-3.json` is an error naming the two flags |
   | **The reply has line numbers.** Each line is the line number right-aligned in six columns, then `→` (U+2192), then the line's text; lines are joined with LF. A source ending in LF shows a last numbered line with nothing after the arrow. The adapter strips the prefixes in one parser: every line must start with its number (1, 2, 3, … with no gap) and `→`, or the whole reply is refused as `capability_unavailable` with `details.reason` `unexpected_reply` (raw text in `details.studio_text`), so a format change can't silently corrupt a comparison. Joining the stripped lines with LF gives the source byte for byte (checked against `inspect_instance`'s `Source` for `FixtureDoorLogic`: equal). | D1: `02-…-entire.json` vs `09-inspect_instance-FixtureDoorLogic.json` |
   | `script_read` takes the same dot path as `inspect_instance`. A missing script replies `Script not found at path: <path>`; a non-script replies `Object at path is not a script type. Found: <Class>`. Each maps to one 0005 error in `errors.rs`, the same codes 0007 rule 7 gives `inspect_instance`'s missing path and wrong kind, raw text in `details.studio_text`. **`script_read` doesn't detect ambiguity**: for two same-named siblings it silently picked one (`08-…-ambiguous.json`), so the adapter's ambiguity check below is required, not optional. | D2 |
   | `script_read` returns the script editor's live text, keystroke by keystroke (a reply caught a half-typed line), and closing the tab changed nothing more: Studio has no separate "saved" source in an ordinary place. So a person's typing counts as Studio differing (`studio_differs`), and a write against it is refused. That is the safe direction; no change to the design. | D3: `2-d3/13-watch.json` |
   | `script_read` and `inspect_instance` add no undo waypoint (one Undo after the run undid Rik's own earlier change), so `sync.check` may run often. | D4: NOTES.md |
   | `inspect_instance` returns `className`, `Enabled`, `Disabled` and `RunContext` for a `Script` (as the text `Enum.RunContext.<Name>`, which the integration check parses), and `Source` for every script kind. It isn't used as the readback, because only `script_read` was shown to see the editor's live text; using `inspect_instance` alone (one call per script instead of two) is left to a later ID once its `Source` is shown live too. | D5: `09`–`11-inspect_instance-*.json` |
   | **An empty script's reply is empty.** `script_read` of a script whose `Source` is `""` answers with no output at all, and not as an error; the parser reads a non-error reply with no text (no content item, or one empty text item, which the connection can't tell apart) as an empty source. Every other shape is still refused as above. | Rik's live run, macOS, 2026-12-16, Q2: an empty `LiveEmpty` ModuleScript |
   | `script_read` matches paths case-insensitively, and so do `inspect_instance` and `search_game_tree`: with a mapping to `serverscriptservice`, `sync.check` read back the scripts under `ServerScriptService` and found them `integrated`. | Rik's live run, macOS, 2026-12-16, Q3 |
   | Script Sync leaves a file's CRLF line endings on disk unchanged while Studio's `Source` has LF; the comparison's CRLF-to-LF rule (rule 6) already makes them match. | Rik's live run, macOS, 2026-12-16, Q1 |
   | Script Sync saves a script edited in Studio to disk without a trailing newline; the comparison's one-trailing-LF rule (rule 6) already makes it match a source that has one. | Rik's live run, macOS, 2026-12-16, step 4 |

   The adapter checks a script path is unambiguous the way `studio.read` does (0007 rule 8), once per script per operation. Script readback never issues a Studio revision or baseline (0007 rule 9): a script's state is tracked by file revision (rule 6), so `sync.status`' `instances` list is unchanged by 1.6. A missing or changed `script_read` in the contract check turns off only script readback (`capability_unavailable`, reason `contract`); the contract table in 0007 rule 5 gains the row "script readback (`sync.check`, `sync.write_script`): `script_read`, `inspect_instance`, `search_game_tree`".

8. **The states for a script.** One change per file, resource `{kind: "file", id: "<path relative to the project folder, with />"}`:
   - **`written`:** the file on disk holds the new bytes, confirmed by re-reading it after the rename.
   - **`synced`:** Studio's source for the mapped script matches the file (rules 6 and 7), read back after the write: acknowledgement `readback`, the sync tool having moved it and an independent read having seen it.
   - **`integrated`:** synced, and the script is where the mapping says, with the class (and `RunContext`, where the table gives one) its file name implies, and, for a `Script` or `LocalScript`, `Enabled` is true, read through `inspect_instance`. A script that is synced but fails this is reported `synced`, with a reason: `wrong_class`, `wrong_run_context` or `disabled`.
   - **`verified`: never set by 1.6** (Rik's call). §23 and 0005 R7 need a test or readback record *of that change*, and for a script, "the text arrived" is what `synced` already says; what it does is a test's job (phase 4, and 1.8's evidence records). So no 1.6 result has a `verified` change, and a test asserts it.
   - **`unknown`:** the rename was attempted but its outcome can't be confirmed (the re-read fails), so the file may hold either text. Studio failing after the write leaves the change `written`, never `unknown`: the file is confirmed, only Studio's side is open.

   A file the daemon has seen **behind**: Studio's normalised text equals the text the file had before a `sync.write_script` this daemon made (it keeps a digest of the normalised prior text per file in memory, with the revision it wrote). Then the sync tool hasn't delivered yet, and the file is `written`, not in conflict. A write made while Studio is still behind an earlier write of this daemon to the same file (found behind at step 3 of rule 9, or not read there), with the file still at that write's revision, keeps that write's prior texts as well as its own (at most 16, oldest dropped first), so a sync tool catching up one write at a time is still behind and not a conflict (updated 2026-12-16 after the PR 16 review: before, a second write while Studio lagged was reported `studio_differs` and blocked later writes). For a file that write created, a script still missing in Studio is behind in the same way. Any other difference is `studio_differs`: someone edited one side and BetterStudio can't tell which (1.7 and Git resolve it, §23).

9. **The conflict check and the wait in `sync.write_script`.** In order:
   1. Resolve and check the path (0006 rule 7; inside the request's or session's scope, 0006 rule 8) and its mapping: outside the roots is `path_outside_project`; not a mapped script file is `invalid_request`. Nothing is written.
   2. **File check:** if the file exists, `expected_revision` must equal its revision, and if the file doesn't exist, `expected_revision` must be absent; otherwise `failed` with `stale_revision`, nothing written. So no file is ever overwritten blind: an agent first gets the revision from `sync.check`.
   3. **Studio check**, when a `studio_id` is given or filled (rule 12) and Studio answers: if Studio's copy of the script differs from the file's current bytes and isn't merely behind (rule 8), or the file is absent and Studio already holds a script at that path whose text isn't `content`, `failed` with `stale_revision` (`details.reason` `studio_differs` or `studio_has_script`), nothing written. A Studio that can't be reached doesn't stop the write; the result warns that Studio wasn't checked. When the server goes away during the check, it is made once more on a new one (decision 0014 rule 2). *[Updated 2026-12-21 by decision 0014 rule 2, accepted by Tay. The original text was: "A Studio that can't be reached doesn't stop the write; the result warns that Studio wasn't checked."]* A check that never got its turn, because BetterStudio had Studio for something else during all of its 10 seconds (a test run, say), does stop it: `failed`, `capability_unavailable`, reason `studio_busy`, `retriable`, nothing written (decision 0013 rule 4). *[Added 2026-12-21 by decision 0013 rule 4, accepted by Rik. This sentence is new; there was no original text.]* When the request gives `expected_studio_revision` (`sync.write_script` v2) and Studio's text revision equals it, this check passes even though Studio differs from the file; if it differs, or Studio can't be read, the write is refused and nothing is written (decision 0010 rule 8). *[Updated 2026-12-17 by decision 0010 rule 8, accepted by Rik. The original text was: "Resolving a conflict is 1.7's."]*
   4. A dry run stops here: the change `planned`, acknowledgement `none`.
   5. **Write** through a temporary file in the same folder and a rename (creating missing folders only inside the roots), re-read, and record the change `written`, `revision_after` the new file revision, acknowledgement `destination`. Steps 2 to 5 run in the file's turn, one write at a time per file (decision 0014 rule 9), so two sessions can't interleave a check and a rename; *[Updated 2026-12-21 by decision 0014 rule 9, accepted by Tay. The original text was: "Steps 2 and 5 run under one per-project lock in the daemon, so two sessions can't interleave a check and a rename;"]* the wait below runs outside it. An editor or another program writing the file between the check and the rename can't be stopped (the same limit 0006 rule 7 names for links).
   6. **Wait for Studio:** read back every **250 ms** for up to `wait_seconds` (default **10**, at most **30**, `0` meaning one readback straight after the write; more than 30 is `invalid_request`). Matched: `synced`, acknowledgement `readback`, then one integration check (rule 8). The wait ends at the first readback that starts after the deadline. A readback that fails because the server process timed out or its connection broke doesn't end the wait: the next one starts a new server (0007 rule 1); one whose `studio_id` answers "not connected" ends it (decision 0010 rule 15). *[Added 2026-12-17 by decision 0010 rule 15, accepted by Rik. This sentence is new.]* (D6: Script Sync delivered a saved file in about 0.7 s on Rik's Mac, so 10 s stays the default.) The front doors wait for a `sync.write_script` result for its descriptor's `deadline_seconds` plus 10 s (decision 0010 rules 16 and 18), and the daemon answers by 25 s plus its `wait_seconds`, so a write at the 30-second maximum answers `partially_applied` with `timeout` instead of the client giving up first. *[Updated 2026-12-17 by decision 0010 rules 16 and 18, accepted by Rik. The original text was: "The front doors wait for a `sync.write_script` result for their usual 30 s **plus** its `wait_seconds` (left out counts as 30), so a write at the 30-second maximum answers `partially_applied` with `timeout` instead of the client giving up first (updated 2026-12-16 after the PR 16 review)."]*

   **Results** (each passes 0005's `validate()`):

   | Outcome | Status | Change state | Error or warning |
   |---|---|---|---|
   | Integrated | `succeeded` | `integrated` | — |
   | Synced, not integrated | `succeeded` | `synced` | warning naming the reason (`wrong_class`, `wrong_run_context`, `disabled`) |
   | Not synced within `wait_seconds` (Rik's call) | `partially_applied` | `written` | `timeout`, `retriable: true`, "the file is written; Studio hasn't got it yet; run `sync.check` later" |
   | Studio unreachable or `script_read` unavailable after the write | `partially_applied` | `written` | that error (`not_connected` or `capability_unavailable`) |
   | No Studio chosen (no `studio_id` given or remembered) | `partially_applied` | `written` | `not_connected`, `details.reason` `no_studio_chosen`, `retriable: false`, "run `betterstudio connect`, then `sync.check`" |
   | While waiting, Studio's copy differs from both the new file and the text it replaced, and the file is still what this write left (an edit arrived in Studio) *[Updated 2026-12-21 by decision 0014 rule 10, accepted by Tay. The original text was: "While waiting, Studio's copy differs from both the new file and the text it replaced (an edit arrived in Studio)"]* | `partially_applied` | `written` | `stale_revision`, `details.reason` `studio_differs` |
   | While waiting, the file is no longer what this write left, and Studio doesn't show this write's text (another write, or an edit made in Studio that the sync tool saved) | `partially_applied` | `written` | `stale_revision`, `details.reason` `file_changed`, `cause` `while_waiting` (decision 0014 rule 10) *[Added 2026-12-21 by decision 0014 rule 10, accepted by Tay. This row is new; there was no original text.]* |
   | The file's turn didn't come within 10 s, or the daemon is stopping | `failed` | none | `timeout`, or `not_connected` when stopping, `details.reason` `file_turn`, `retriable: true` (decision 0014 rule 9) *[Added 2026-12-21 by decision 0014 rule 9, accepted by Tay. This row is new; there was no original text.]* |
   | Refused at steps 1–3 | `failed` | `planned` | that error |

   `revision_before` is the file's revision when the write started (absent for a new file); `revision_after` is present once the change is `written` (0005 R6, R11, R12). Idempotency keys follow 0006 rule 10 unchanged; a `partially_applied` result keeps its key.

10. **Git: reported, never written** (Rik's call). Per file, `git_state` is `tracked` (no change), `modified` (any staged or unstaged change, a new file added to the index included), `untracked` or `ignored`, and the repository's `head` is reported once. They come from two fixed argument lists, run by the daemon as a child process with no shell, the project folder as working directory, stdin closed, stderr discarded, `GIT_OPTIONAL_LOCKS=0`, `GIT_TERMINAL_PROMPT=0` and `GIT_LITERAL_PATHSPECS=1` set (so a file name starting with `:` isn't read as pathspec magic), and `GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE`, `GIT_OBJECT_DIRECTORY`, `GIT_ALTERNATE_OBJECT_DIRECTORIES`, `GIT_COMMON_DIR`, `GIT_NAMESPACE`, `GIT_CONFIG_PARAMETERS` and `GIT_CONFIG_COUNT` cleared, a **5-second** timeout (kill and wait), and a **1 MiB** output cap:
    - `git -c core.fsmonitor=false rev-parse --show-prefix --verify --quiet HEAD` (`--show-prefix` maps porcelain's repository-root paths back to the project folder; `--verify --quiet` makes a repository with no commit report no `head` instead of an error)
    - `git -c core.fsmonitor=false status --porcelain=v2 -z --untracked-files=all --ignored=matching -- <paths>` (updated 2026-12-16 after the PR 16 review: `--untracked-files=all` added, because `git` refuses `--ignored=matching` when the repository or the person sets `status.showUntrackedFiles=no`, which made every file `not_available`)

    `-c core.fsmonitor=false` is required: a repository's own `.git/config` can name an fsmonitor program, which `git status` would otherwise run, and the repository is untrusted (§13.6). `git` is found on `PATH`, unlike auto-start's own executable (0008 rule 2), because it is the person's tool. Long path lists are split into several `status` runs of at most 16 KiB of paths each (Windows' command-line limit); with no paths, `status` isn't run. **Residual risk:** `-c core.fsmonitor=false` closes only fsmonitor; a planted `.git/config` can still name a filter driver (`filter.<name>.clean`) that `git status` may run when the index's stat data is stale. 1.6 accepts this (a repository whose `.git` folder was planted, such as one unpacked from an archive, is already running the person's `git` with its config whenever they use it), and the PR lists it as an open call for Rik. If it is missing, the folder isn't a repository, it times out or its output doesn't parse, every Git field is `not_available` with a reason and everything else works. BetterStudio never runs any other Git command: no commit, checkout, add, reset, stash, fetch or config write. Filesystem conflicts are the person's, through normal Git workflows (§23).

11. **Operations.** Registered in `core/src/ops/sync.rs` (0006 rule 9); inputs refuse unknown fields; schemas generated (0003 rule 5, 0004 rule 4).

    | Operation | Side effects | Input | Output | Duration | Cost | Editor |
    |---|---|---|---|---|---|---|
    | `sync.check` v1 | `read_only` | `{studio_id?, paths?}`. `paths` relative to the project folder; default every mapped script file, sorted, capped at **500** with a warning | `{tool, mapping_source, studio_id?, warnings, git_head?, files: [{path, studio_path?, class_name?, run_context?, revision?, studio_revision?, git_state, state, reason?}]}` (`studio_revision` on each file whose script was read, decision 0010 rule 6). *[Updated 2026-12-17 by decision 0010 rule 6, accepted by Rik. The original text was: "files: [{path, studio_path?, class_name?, run_context?, revision?, git_state, state, reason?}]}`."]* `state` is `written`, `synced`, `integrated`, `studio_differs`, `missing_in_studio`, `unmapped` or `not_checked`; `reason` says why for every state but `integrated` (`disabled`, `no_studio_chosen`, a 0005 error code, rule 4's naming reasons). `changes` is empty; status `succeeded`, with a warning when Studio couldn't be read (every file `not_checked`; revisions and Git still reported, §13.6). Remembers each file's state, revision and time in daemon memory for `sync.status` | `seconds` | per script, one `script_read`, one `inspect_instance` and one `search_game_tree`; **no `execute_luau`, so no undo waypoint** (D4 confirms `script_read`'s); one `git status` | yes |
    | `sync.write_script` v2 *[Updated 2026-12-17 by decision 0010 rule 8, accepted by Rik. The original text was: "`sync.write_script` v1"]* | `changes_project` (changes a file in the project; never touches the place itself and never saves it) | `{studio_id?, path, content, wait_seconds?, expected_studio_revision?}` (a Studio text revision, decision 0010 rules 6 and 8) *[Updated 2026-12-17 by decision 0010 rule 8, accepted by Rik. The original text was: "`{studio_id?, path, content, wait_seconds?}`"]* plus the envelope's `expected_revision` (a file revision), `dry_run`, `idempotency_key` | one change as rule 9 says; `output`: `{path, studio_path, class_name, run_context?, revision, state, reason?, studio_checked}` | `seconds` | one file write; Studio calls as `sync.check` for one script, then the same three calls (`script_read`, `inspect_instance`, `search_game_tree`) for each 250 ms poll while waiting; **no `execute_luau`, no undo waypoint** from BetterStudio; the sync tool's own edit in Studio may add one: creating a new script through Script Sync does (Rik's live run, macOS, 2026-12-16, 7a: one Undo removed the new `LiveEmpty`, and Script Sync, still on, then deleted its file from disk) | yes |
    | `sync.status` v2 | `read_only` | `{studio_id?}` | v1's `project`, `studio_id?` and `instances`, unchanged, plus `scripts: {state: "available" \| "not_available", reason?, tool?, mapping_source?, warnings, git_head?, files: [{path, studio_path, class_name, run_context?, revision?, git_state, last_state?, last_reason?, last_checked?, changed_since_last_check?}]}` (capped at 500). `last_reason` is the reason that state was seen with, where it had one. `last_state` is shown only when the file's revision still equals the one that state was seen at; otherwise `changed_since_last_check: true` and no state. Also `daemon_run`, `daemon_started`, `in_doubt` (instances with a write in doubt) and `lost` (the lost list), added optional fields (decision 0010 rules 11 and 17). *[Added 2026-12-17 by decision 0010 rules 11 and 17, accepted by Rik. These fields are new.]* Also `unknown_outcomes?`, changes never confirmed, read from `.betterstudio/evidence.db` and left out, with a warning, when the count would be incomplete (decision 0012 rule 12). *[Added 2026-12-21 by decision 0012 rule 12, accepted by Rik. This field is new.]* | `instant` | reads the mapping, file revisions and Git from disk, states from memory and `.betterstudio/evidence.db`, where it may also save records of changes whose outcome was never saved (decision 0012 rule 12); **never starts `StudioMCP` and never calls Studio** *[Updated 2026-12-21 by decision 0012 rule 12, accepted by Rik. The original text was: "reads the mapping, file revisions and Git from disk and states from memory; **never starts `StudioMCP` and never calls Studio**"]* | no |

    `sync.status` v1 is removed, not kept beside v2: its only script answer was `not_available`, and both front doors run the newest version (0008 rule 13). Nothing in 1.6 is `external` or `irreversible`, and nothing needs approval. Memory is per daemon and per project, and nothing is persisted (1.8 decides what to keep).

12. **How the operations get a `studio_id`.** `studio_id` is optional in all three inputs, so a write works with no Studio at all (rule 9). The front doors fill it from `.betterstudio/studio.json` when left out for **`sync.check`, `sync.read_script` and `sync.write_script`, by name** *[Updated 2026-12-17 by decision 0010 rule 7, accepted by Rik. The original text was: "for **`sync.check` and `sync.write_script`, by name**"]*, in the same `frontdoor` function that fills it for operations whose input requires it. Neither calls `execute_luau`, so filling adds no hidden undo waypoint, which was 0008 rule 8's reason for never filling `studio.probe`. **This amends 0008 rule 8**, whose filling covers only inputs that *require* `studio_id`; on acceptance, rule 8 reads "…only for operations whose input requires it, and for `sync.check` and `sync.write_script` (decision 0009 rule 12)…". The adapter still always receives an explicit `studio_id` and never picks a Studio (0007 rule 6); with no remembered Studio, nothing is filled and Studio isn't checked (`no_studio_chosen`).

13. **Front doors.** CLI: `betterstudio sync status` prints the scripts section (human text, or `sync.status`' envelope with `--json`, 0008 rule 5); `sync.check` and `sync.write_script` are reached through `op run` (`sync.write_script` needs `--write`, 0008 rules 3 and 4; exit codes are 0008 rule 6's: a timeout while waiting for Studio is `partially_applied`, so exit 4, and one while waiting for the file's turn is `failed`, so exit 1 (decision 0014 rule 9); *[Updated 2026-12-21 by decision 0014 rule 9, accepted by Tay. The original text was: "a timeout is `partially_applied`, so exit 4;"]* a conflict exits 6). A new changing command, **`betterstudio sync map <dir> <studio-path> [--tool script_sync] [--yes]`** (`--tool` takes only `script_sync`, its default; a Rojo project needs no `sync map`), listed under "Changes something" in help: it checks `<dir>` with core's path function, refuses a `<studio-path>` that isn't a dot path of non-empty names, checks the merged mapping with the same rules the loader applies (the filesystem crate's one check: no overlapping `dir`s, no `studio_path` named twice compared without case) and refuses with a message saying how to fix it, asks on a terminal before writing (`--yes` skips the question; `--json` or no terminal needs `--yes`, exit 2 otherwise), adds the folder to `.betterstudio/sync.json` or replaces the entry with the same `dir`, refuses when `sync.json` names `rojo`, writes through a temporary file and a rename, and never starts the daemon.

14. **MCP family.** A new tool **`script_change`** holds `sync.write_script`, with `readOnlyHint: false`, `destructiveHint: true` (it overwrites a file's contents; Git or an editor can restore it, BetterStudio can't), `idempotentHint: false`, `openWorldHint: false`. It is added to `frontdoor`'s `mcp_family`, as 0008 rule 13 asks for a changing `sync.*` operation; later changing `sync.*` operations stay in no family until named. `sync.check` and `sync.status` join `project` automatically as read-only `sync.*` operations. **On acceptance, 0008 rule 13's family table** gains the row `script_change` | `sync.write_script` | `readOnlyHint: false`, `destructiveHint: true`, `idempotentHint: false`.

15. **`studio.set_properties` keeps refusing script source, for good** (Rik's call). `Source` and `LinkedSource` stay refused with `permission_denied` before any call to Studio, dry runs included, with the same `details.reason` `script_source_until_1_6`, kept so clients that match on it don't break; only the message changes, to name `sync.write_script`. **On acceptance, 0007 rule 7's row** is replaced, marked as Rik's amendment format asks, with: "`studio.set_properties` names `Source` or `LinkedSource` (a script's source), dry run or not | Rik, 2026-12-15; decision 0009 rule 15 | `permission_denied`, `details.reason` `script_source_until_1_6` naming the property, refused by the adapter before any call to Studio, every change `planned`; script source changes go through `sync.write_script` and the project's sync tool (0009) | no", and **rule 13's** clause "so until 1.6 `studio.set_properties` refuses `Source` and `LinkedSource`" reads "and `studio.set_properties` refuses `Source` and `LinkedSource` for good (0009 rule 15)". Rule 12's table cell changes the same way.

16. **What 1.6 leaves to later IDs.** Resolving conflicts, reconnect-then-readback flows and Git merges (1.7; 1.6 only refuses a stale write and reports `studio_differs`); evidence records (1.8); script states, which stay in memory (decision 0012 rule 13); `verified` for scripts (phase 4); and a file-to-instance ID mapping that survives renames and moves (its own roadmap ID, which Rik and Tay pick, decision 0012 rule 15; until then *[Updated 2026-12-21 by decision 0012 rules 13 and 15, accepted by Rik. The original text was: "evidence records, `verified`, persisting states, and a file-to-instance ID mapping that survives renames and moves (1.8; until then"]* a script's identity is its project-relative path, which §23 says is not enough across moves, so a moved file is a new resource); several agents writing at once beyond the per-project write lock (1.10); a second client (1.9); deleting, renaming or moving scripts as operations; non-script instances, attributes and tags (Studio-authoritative, and Script Sync drops them); watching files continuously; running or installing Rojo or Script Sync; `.plugin.*` scripts, nested Rojo projects, meta files and `globIgnorePaths`.

### Calls that are Rik's

Rik's answer, 2026-12-16: all seven defaults below, as written. He will install Rojo, so Stage 6 runs a live Rojo check alongside Script Sync (D8 and LIVE.md). Rik accepted the record on 2026-12-16.

- **Who moves scripts** (rule 1): the project's sync tool; BetterStudio writes files and reads back. Default: yes.
- **Which tools** (rules 3, 4): both Rojo and Script Sync, by reading their mappings, with Script Sync's declared once in `.betterstudio/sync.json` through `sync map`. Live proof uses Script Sync; Rojo is proven by CI only unless Rik installs it (D8). Default: yes.
- **What each state means, and never `verified` in 1.6** (rule 8). Default: as written.
- **Waiting: 250 ms polls, 10 s default, 30 s cap, and a timeout is `partially_applied`** (rule 9). Default: as written.
- **Git reported, never written, through the person's `git`** (rule 10). Default: as written.
- **`studio.set_properties` refuses script source for good** (rule 15), with the 0007 amendment as written.
- **Filling `studio_id` for `sync.check` and `sync.write_script`** (rule 12), with the 0008 amendment as written.

### Questions this record answers

| Question | Asked by | Answered in |
|---|---|---|
| Rojo or Script Sync plus Git | roadmap 1.6, §23 | Rules 1, 3, 4, 10 |
| Written, synced, integrated and verified as different states | roadmap 1.6, §23, 0005 rule 3 | Rule 8 |
| "If a model changes a file but Studio has not received it, the operation remains unsynchronized" | §23 | Rules 8, 9 (`written` and `partially_applied`) |
| Local scripts authoritative through the configured sync tool; authority declared per domain | §23 | Rule 1 |
| Baseline revision, affected resources, ownership, expected values, change plan, application result, destination readback | §23 | Rules 6, 8, 9 (`revision_before`, the file resource, rule 1, `expected_revision`, dry run, `changes`, readback) |
| Check conflicts before mutation; stop stale agent mutations after a human edit | §23, §13.6 | Rule 9 steps 2–3 |
| Record a new revision only on acknowledgement or independent inspection | §23, 0005 R6, R11 | Rules 6, 9 |
| Names and paths alone aren't identity | §23 | Rule 16 (an ID mapping's own roadmap ID, decision 0012 rule 15), rule 4 *[Updated 2026-12-21 by decision 0012 rule 15, accepted by Rik. The original text was: "Rule 16 (1.8), rule 4"]* |
| Filesystem conflicts through normal Git workflows | §23 | Rules 9, 10 |
| Identify source ownership per domain during onboarding; configuration only with permission | §13.2 | Rules 1, 3, 13 (`sync map`) |
| JSON output; read-only commands distinguishable; same operations behind CLI and MCP | §13.3, 0008 rules 3, 5, 14 | Rules 11, 13, 14 |
| Reject traversal outside the roots; untrusted repository content | §13.6, 0006 rule 7 | Rules 3, 5, 9 |
| On timeout keep partial effects and read back; keep reads working when a dependency is missing | §13.6 | Rules 9, 10, 11 |
| Script reads and writes, Rojo, Script Sync and Git belong to 1.6 | 0007 rule 13, 0008 rules 10, 15 | Rules 1–16 |
| `set_properties` refuses `Source` and `LinkedSource` until 1.6 | 0007 rules 7, 13 | Rule 15 |
| `studio_id` always explicit; filled from `studio.json` | 0007 rule 6, 0008 rule 8 | Rule 12 |
| A changing `sync.*` operation needs a family entry | 0008 rule 13 | Rule 14 |
| `sync.status` "1.6 fills in scripts here" | 0008 rules 10, 11 | Rule 11 |
| What `script_read` returns, and whether it costs an undo waypoint | survey R13, 0007 | Rule 7 (settled by Rik's diagnostic and live runs) |
| Synced scripts can't carry an ID attribute | survey R06, "Stable IDs" | Rules 1, 16 |

## Options considered

- **Who moves the script into Studio** (Rik's call)
  - **A. BetterStudio writes `Source` itself through an `execute_luau` template.** Works with no sync tool installed. Not chosen: it makes BetterStudio a third sync tool racing the person's own (Rojo would overwrite it from disk, Script Sync would write it back to disk), it adds an undo waypoint per write, and §23 says to use Script Sync or Rojo.
  - **B. Through the project's sync tool, with BetterStudio reading back. Chosen** (rule 1).
- **Which tools 1.6 supports** (Rik's call)
  - **A. Script Sync only.** Nothing to install, and it's Roblox's own. Not chosen: many existing games use Rojo, and its mapping is a file BetterStudio can read without asking anyone.
  - **B. Rojo only.** Not chosen: needs an install and a running server, and §23 names both.
  - **C. Both, by reading their mappings. Chosen** (rules 3, 4).
- **Where Script Sync's mapping comes from**
  - **A. Read it out of the place.** Not chosen: Studio keeps it inside the place, and no allowlisted tool reads it.
  - **B. Infer it by matching file names against the Studio tree.** Not chosen: names repeat, and §23 says names and paths aren't identity.
  - **C. The person declares it once in `.betterstudio/sync.json`. Chosen** (rule 3).
- **What a file revision is**
  - **A. Modification time and size.** Cheap. Not chosen: editors and Git rewrite times, and two agents could see different revisions for the same bytes.
  - **B. A counter in daemon memory, like `studio:<run>:<n>`.** Not chosen: a file outside the daemon changes with no counter, and the counter means nothing after a restart.
  - **C. SHA-256 of the bytes. Chosen** (rule 6).
- **What `verified` means for a script** (Rik's call)
  - **A. Count Studio's readback as `verified` too.** 0005 rule 3 allows "an independent read" to verify. Not chosen: three of the four states would then mean the same read, and the roadmap asks for them "as different states".
  - **B. Leave `verified` to a test of the change (phase 4, 1.8). Chosen** (rule 8).
- **When the wait runs out** (Rik's call)
  - **A. `succeeded` with a warning.** Not chosen: an agent could read it as done, which §23 forbids ("remains unsynchronized").
  - **B. `partially_applied` with a retriable `timeout`. Chosen** (rule 9). The CLI exits 4 ("needs a readback").
- **How Git is read** (Rik's call)
  - **A. A Git library crate.** Not chosen: a large new dependency for two read-only questions.
  - **B. Read `.git` by hand.** Not chosen: packs, worktrees and submodules make it wrong.
  - **C. The person's `git`, with fixed read-only arguments. Chosen** (rule 10).
- **`set_properties` and script source** (Rik's call)
  - **A. Let it write `Source` now that 1.6 exists.** Not chosen: the same race as "who moves the script", option A.
  - **B. Keep refusing, for good, with the message naming `sync.write_script`. Chosen** (rule 15).
- **`studio_id` for the sync operations**
  - **A. Required, like `studio.read`.** Then 0008 rule 8 fills it unchanged. Not chosen: a write with no Studio chosen would fail outright instead of being `written`, and §13.6 asks reads to keep working.
  - **B. Optional, and filled by name. Chosen** (rule 12).

## Consequences

- **Easier:** an agent changes a script the way it changes any file, and learns from BetterStudio, not hope, whether Studio has it; a person's edit in Studio stops a stale write; Git and Studio state sit side by side in one `sync.check`; 1.7 and 1.8 get one place per fact (file revision, state, Git state) to build conflict resolution and evidence on.
- **Harder:**
  - The person has to run a sync tool, and for Script Sync, declare its folders once per clone with `sync map`.
  - A check costs three Studio calls per script, so a 500-file check takes seconds to tens of seconds.
  - BetterStudio can't tell a person's Studio edit from a sync still on its way unless the daemon made the write itself (rule 8's "behind"); after a restart, or for a file someone else wrote, both are `studio_differs`.
  - A moved or renamed script file is a new resource until the ID mapping lands (decision 0012 rule 15). *[Updated 2026-12-21 by decision 0012 rule 15, accepted by Rik. The original text was: "A moved or renamed script file is a new resource until 1.8's mapping."]*
  - An editor writing a file between the check and the rename isn't caught.

### Revisit if

- Script Sync's behaviour changes: its file table, where it keeps the mapping, or a tool appears that reads its mapping.
- `script_read` leaves the server's tool list, changes its schema, or turns out to add an undo waypoint or return unsaved editor text.
- Rojo's project format or naming changes (for example `emitLegacyScripts`' default).
- The ID mapping (decision 0012 rule 15) needs a different resource ID for scripts than a project-relative path. *[Updated 2026-12-21 by decision 0012 rule 15, accepted by Rik. The original text was: "1.8's ID mapping needs a different resource ID for scripts than a project-relative path."]*
- Studio ships a supported way to write script source with compare-and-set (0001's revisit list), which would make option A of "who moves the script" safe.
