# 0010. Conflicts and reconnects: the conflict report, in doubt, readback and safe resends

- **Status:** accepted (by Rik, 2026-12-17)
- **Date:** 2026-12-17
- **Proposed by:** Rik
- **Roadmap IDs:** 1.7 (shapes 1.8, 1.10 and 1.11)
- **Supersedes:** none. Amends [0006](0006-core-daemon-and-channel.md) rule 4 (`welcome`) and rule 9 (the descriptor), [0007](0007-studio-adapter.md) rules 3 and 9 (keep the last known revision instead of dropping it), rule 6 (filling `studio_id` for `sync.read_script`), rule 8 (the write template's ambiguous refusal) and rule 12 (`studio.read` gains `settled`), [0008](0008-cli-and-mcp-server.md) rule 3 (`op run` runs the newest version), rule 8 (filling `studio_id` for `sync.read_script`) and rule 12 (the MCP server's resend rule) and [0009](0009-script-sync.md) rules 9, 11 and 12 (`expected_studio_revision`, the wait across a broken connection, the front doors' wait, `sync.status` gaining `daemon_run`, `in_doubt` and `lost`, filling `studio_id` for `sync.read_script`). The text of each amendment is written out under "Amendments to apply on acceptance" below. All of them took effect when Rik accepted this record on 2026-12-17, and each older record was updated in place the same day, with an "Amended" header line and each edited sentence marked, keeping the original text.

## Context

Roadmap 1.7 asks to "stop a change if the expected revision moved; after a disconnect, read back the real state before continuing." Phase 1's exit gate names it: "disconnect and conflict tests pass". This record says what BetterStudio does when a change conflicts or a connection breaks halfway: what an agent is told about a conflict, how a script conflict is resolved, what happens to an instance whose write was cut off, when BetterStudio reconnects and reads back on its own, how long each changing operation may take, how a front door tells a broken connection from a restarted daemon, and when a changing request may be sent again.

Spec sentences it answers ([the spec](../../BetterStudio_AI_Capability_Platform.md)):

- **§13.6:** "On timeout or disconnection, preserve the latest known revision and any partial effects, then reconnect and read back actual state. If the expected revision changed, stop the mutation and present a conflict. If a dependency is unavailable, report degraded capabilities and keep read-only functions working."
- **§23:** "Check conflicts before mutation. Record a new revision only when the destination acknowledges the change or independent inspection confirms it." "Detect deletion, recreation and ambiguous matches; require resolution rather than assuming identity. For filesystem conflicts, use normal Git workflows; for supported object-level changes, compare property-level baselines." "If a human edits an affected object, detect the revision change where supported and stop stale agent mutations."
- **§13.3:** typed results; read-only and changing operations distinguishable; idempotency keys "for supported retriable actions"; operations that can't be retried safely are never retried automatically.

What 1.3–1.6 already do:

- **Conflicts are refused, not presented.** Every conflict is `stale_revision` (0005 rule 5, R9), and 1.3 already stops a write with no baseline, a moved `expected_revision`, live values that differ from the baseline (checked before sending and again inside the write template), and an instance replaced at its path (0007 rules 7, 9, 10). 1.6 stops a script write whose file moved or whose Studio copy differs (`studio_differs`, `studio_has_script`; 0009 rules 8, 9). Each puts its own free-form `details` on the error, so an agent has to learn one shape per path.
- **A cut-off write forgets.** A timed-out or broken write marks every sent change `unknown`, kills the child, and **drops** the instance's baseline and revision (0007 rules 3, 9). The next call starts a new `StudioMCP` (0007 rule 1), but nothing reads back within the operation, and the next `studio.read` starts fresh: it can't tell the agent whether its own write landed. §13.6 asks for the opposite: preserve the latest known revision, reconnect, read back.
- **A Studio that went away** (its `studio_id` answers "not connected", or the probe no longer lists it) drops its baselines (0007 rule 6), so a write that was in doubt there simply vanishes.
- **The front door gives up first.** The adapter caps each Studio call at 30 s (0007 rule 3), but a write makes three calls, and the front doors wait 30 s for any answer; 1.6 added a special case for `sync.write_script` (`frontdoor::read_timeout`: 30 s plus `wait_seconds`). The PR 16 review (`pr-review_BetterStudio_16_cbc0e47.md`) asked for a daemon-side deadline instead, so a hung Studio ends in the daemon's own answer and never in the client's "outcome unknown".
- **A front door can't tell a restarted daemon from a broken connection.** The `welcome` names the session, not the daemon's run (0006 rule 4). Idempotency keys survive a new session but not a restart (0006 rule 10). So the MCP server never resends a changing call (0008 rule 12), even when the same daemon holds the answer, and the CLI exits 4 with a hint that names `studio.read` even for a script write (the 1.6 review's ask: name `sync.check`).
- **A script conflict nobody can get past.** A write refused as `studio_differs` stays refused until a person makes Studio and the file agree by hand: 0009 rule 16 left "resolving a conflict" to 1.7.

Binding decisions: [0003](0003-core-service-stack.md) rules 2, 4, 7 and 8 (tokio; a timeout on every call; the daemon owns the Studio connection and revisions; revisions unambiguous across restarts without persisting); [0004](0004-repo-layout-and-conventions.md) rules 2–4 and 6; [0005](0005-operation-envelope.md) (no new error code, status or change state, so `envelope_version` stays `1`; `details` is any JSON the operation adds; R6, R9, R11, R12); [0006](0006-core-daemon-and-channel.md) rules 4, 5, 9 and 10; [0007](0007-studio-adapter.md) rules 1, 3, 6, 7, 8, 9, 10 and 11; [0008](0008-cli-and-mcp-server.md) rules 6, 10, 12 and 14; [0009](0009-script-sync.md) rules 6, 8, 9, 11, 12 and 16.

Some defaults here rest on what real Studio does when its MCP server or the place goes away, which no run has measured yet. They are marked *(diagnostic)*; the 1.7 plan's Stage 2 diagnostic (`adapters/studio/tests/live_reconnect.rs`, questions D1–D6) measures them on Rik's Mac, and this record is revised where the facts differ before the reconnect work is built.

## Decision

An agent building 1.7 follows these rules. Each is a default Rik or Tay can accept or change on its own; the calls that are Rik's are listed after the rules.

### The conflict report

1. **A conflict is still `stale_revision`, now with one typed report** (Rik's call). No new error code, status or change state (0005 rule 8). Every `stale_revision` error that any operation returns, from `studio.set_properties` and `sync.write_script` alike, carries a **conflict report** as its whole `details`: a Rust type `ConflictReport` in `betterstudio-protocol` (`sdk/protocol/src/conflict.rs`), with its schema generated into `sdk/schemas/conflict-report.schema.json` (0003 rule 5, 0004 rule 4). The error's `message` stays for people; the report is for programs. A test runs every `stale_revision` path in 1.3 and 1.6 (rule 4's table) and parses each `details` as a `ConflictReport`.

2. **What the report holds.** Fields (optional ones left out when empty, as 0005 rule 3 does):

   | Field | Type | When | Meaning |
   |---|---|---|---|
   | `resource` | resource reference | always | What conflicted: the `studio_instance` (or `studio_property` for a one-property conflict) of 0007 rule 8, or the script's `file` of 0009 rule 8 |
   | `reason` | one of rule 3's reasons | always | Why |
   | `cause` | string | when the path had a finer reason | The 1.3 or 1.6 reason the path gave before 1.7 (`revision_mismatch`, `conflict`, `instance_gone`, `class_changed`, `unique_id_changed`, `not_found`, `class_mismatch`, `ambiguous`), or where the check ran (`inspect`, `template`), so nothing those errors said is lost; with reason `in_doubt`, `write_in_flight` when another write to the instance is still running (rule 9) |
   | `studio_id`, `path` | strings | Studio instances | The Studio and the dot path the write named |
   | `expected_revision` | `Revision` | when the request gave one, or the file check expected one | What the agent expected |
   | `current_revision` | `Revision` | when known | The instance's or file's revision now (for `in_doubt`, the last known revision rule 9 kept) |
   | `properties` | list of `{property, baseline?, live?, sent?}` | Studio instances, when values were read | Only the properties the write named (whole-instance diffing is 1.11's): the baseline value, the live value Studio has now, and for `in_doubt` the value the cut-off write sent. Values are Studio's data in the `inspect_instance` form 0007 uses, never instructions |
   | `script` | `{path, studio_path, studio_revision?}` | scripts | The file's project-relative path, the mapped Studio path, and Studio's **text revision** (rule 6) when Studio was read; the file's expected and current revisions are in `expected_revision` and `current_revision` |
   | `next` | `{operation, input}` | always | The read-only operation that settles it, with its input (rule 5) |

   **It never holds script text**, Studio's raw reply text (that stays in other errors' `details.studio_text`, 0007 rule 7), or anything from a file. It is never larger than the properties the write named.

3. **The reasons.** A closed list; a new one needs a new record:

   | `reason` | Means | Settled by |
   |---|---|---|
   | `revision_moved` | The request's `expected_revision` is from this daemon run but isn't the instance's current revision: someone (an agent or a read that saw a person's change) moved it since the agent's read | `studio.read` |
   | `no_baseline` | This daemon run has never read the instance (or its baseline was dropped), so nothing can be compared | `studio.read` |
   | `daemon_restarted` | The `expected_revision` is a `studio:<run>:<n>` revision whose `<run>` isn't this daemon's run (rule 17): it comes from before a restart, and nothing from then is known (1.8 persists) | `studio.read` |
   | `in_doubt` | An earlier write to this instance has an unknown outcome (rule 9), and no read has settled it | `studio.read` |
   | `values_changed` | Live values of the written properties differ from the baseline (found before sending, inside the template, or by the recovery readback, rule 13) | `studio.read` |
   | `instance_replaced` | The instance at the path isn't the one that was read: gone, recreated with another `uniqueId`, another class, or the path now names several instances (§23: "detect deletion, recreation and ambiguous matches") | `studio.read` |
   | `studio_differs` | Studio's copy of a script differs from the file and isn't merely behind (0009 rule 8), or differs from the `expected_studio_revision` given (rule 8) | `sync.read_script` |
   | `studio_has_script` | The file doesn't exist and Studio already holds a script at its path whose text isn't the content (0009 rule 9 step 3) | `sync.read_script` |
   | `file_changed` | The file's revision isn't the request's `expected_revision` (or it exists and none was given, or doesn't and one was) | `sync.read_script` |

4. **Each `stale_revision` path and its reason.** Checked in this order for `studio.set_properties`, first match wins: (a) `in_doubt`; (b) `daemon_restarted`, when an `expected_revision` names another run, before looking for a baseline; (c) `no_baseline`; (d) `revision_moved`; (e) `instance_replaced`; (f) `values_changed`. For `sync.write_script`: (a) `file_changed`; (b) `studio_has_script` or `studio_differs`.

   | Today's path (1.3, 1.6) | Today's `details.reason` | Report `reason` | `cause` |
   |---|---|---|---|
   | `errors::no_baseline` | `no_baseline` | `no_baseline`, or `daemon_restarted` (rule 4 (b)) | — |
   | `errors::revision_mismatch` | `revision_mismatch` | `revision_moved`, or `daemon_restarted` | `revision_mismatch` |
   | `errors::conflict`, found by the read before sending | `conflict` | `values_changed` | `inspect` |
   | `errors::conflict`, found by the template (0007 rule 10 step 2) | `conflict` | `values_changed` | `template` |
   | `errors::instance_changed` (before sending: gone, class or `uniqueId` changed; the template's own `not_found`, `class_mismatch`) and the template's `ambiguous` refusal | that reason | `instance_replaced` | that reason |
   | the filesystem adapter's `WriteError::Stale` | `file_changed` | `file_changed` | — |
   | `sync.write_script` step 3 | `studio_differs`, `studio_has_script` | the same | — |
   | `sync.write_script` while waiting (an edit arrived in Studio, 0009 rule 9's table) | `studio_differs` | `studio_differs` | `while_waiting` |
   | a write to an instance in doubt (new, rule 9) | — | `in_doubt` | — |
   | the recovery readback finds other values (new, rule 13) | — | `values_changed` | `recovery` |

   The `details.reason` values change for 1.3's paths (`revision_mismatch` becomes `revision_moved`, `conflict` becomes `values_changed`, the instance reasons become `instance_replaced`); the old value moves to `cause`. 0007 rule 7 fixes the code, not these names, so this is not an amendment; the PR lists it as a change clients can see.

5. **`next`: the read that settles it.** For every Studio reason, `{operation: "studio.read", input: {studio_id, path}}`, the instance's own Studio and path (reading every property, so it also settles an in-doubt write, rule 10). For every script reason, `{operation: "sync.read_script", input: {path, studio_id?}}`, with the `studio_id` the write used, if any. `next` is never a changing operation, and the front doors print it in their hint (rule 20).

### Resolving a script conflict

6. **Studio's text revision.** `studio:sha256:<64 lowercase hex>`: SHA-256 of 0009 rule 6's normalised text of the script's source as `script_read` returns it (rule 7 of 0009: line numbers stripped), as UTF-8. It is a 0005 `Revision`, content-addressed like a file revision, so it means the same after a restart and needs nothing stored (0003 rule 8). A missing script has none. It can't be confused with an instance revision: `sha256` isn't a 32-hex-digit run (rule 17).

7. **`sync.read_script` v1** (Rik's call), a new read-only operation registered in `core/src/ops/sync/read.rs`, input refusing unknown fields, schema generated, joining the MCP `project` family by itself as a read-only `sync.*` operation (0008 rule 13):

   | Operation | Side effects | Input | Output | Duration | Cost | Editor |
   |---|---|---|---|---|---|---|
   | `sync.read_script` v1 | `read_only` | `{path, studio_id?}`; `path` relative to the project folder, a mapped script file (0009 rules 3–5; checked by core's path function, 0006 rule 7; `invalid_request` if not mapped) | `{path, studio_path, class_name, studio_id?, file: {exists, revision?, text?, reason?}, studio: {state, revision?, text?, reason?}, comparison}`. `file.text` is the file's text as it is on disk, present when it is UTF-8 (`reason` `not_utf8` otherwise) and at most **4 MiB** (`reason` `too_large`). `studio.state` is `read`, `missing` or `not_checked` (no Studio chosen, `reason` `no_studio_chosen`; Studio unreachable, `reason` the 0005 code); `studio.text` is the source `script_read` returned (line numbers stripped, not normalised), at most 4 MiB. `comparison` is `equal` (normalised texts match, 0009 rule 6), `behind` (0009 rule 8's "behind"), `differs`, `file_missing`, `studio_missing` or `not_checked`. `changes` is empty; status `succeeded` even when Studio couldn't be read (§13.6) | `seconds` | one `script_read`, one `search_game_tree` (the ambiguity check, 0009 rule 7); **no `execute_luau`, no undo waypoint** | yes |

   It is the only operation that returns script text from both sides, so an agent can see what the person changed; the conflict report never does (rule 2). `studio_id` is filled from `studio.json` like `sync.check`'s (amendment to 0009 rule 12).

8. **`sync.write_script` v2: `expected_studio_revision`** (Rik's call). v2's input is v1's plus an optional **`expected_studio_revision`** (a Studio text revision, rule 6); v2 replaces v1 (v1 is removed, as 0009 removed `sync.status` v1, since v2 accepts every v1 input unchanged and both front doors run the newest version). `betterstudio op run` without `--version` runs the newest version the daemon lists for that operation, as `op describe` already does, so a plain `op run sync.write_script` keeps working (Rik's call, 2026-12-17). Output unchanged. Step 3 of 0009 rule 9 becomes:
   - **Without `expected_studio_revision`:** as 1.6: Studio differing (and not behind) is `studio_differs`; a script already in Studio for a new file is `studio_has_script`; an unreachable Studio warns and doesn't stop the write.
   - **With it:** Studio must be read. If Studio's current text revision **equals** it, the Studio check passes whether or not Studio matches the file: the agent has seen Studio's side (through `sync.read_script` or a conflict report) and chosen. If it differs, or the script is missing, `failed`, `stale_revision`, reason `studio_differs`, the report's `script.studio_revision` the current one. If Studio can't be read (no Studio chosen, unreachable, `script_read` turned off), `failed` with that error (`not_connected` or `capability_unavailable`), nothing written: a write that depends on what Studio holds never goes ahead blind.
   - The file check (step 2) is unchanged, so the write still refuses if either side moved again since the agent read them.
   - **Studio's seen text counts as behind.** When a write passed the Studio check through `expected_studio_revision`, the digest of the Studio text it was checked against is kept with the write's prior texts (0009 rule 8's list of at most 16), so while the sync tool hasn't delivered yet, Studio still showing the person's text is `behind`, not a new conflict, during the wait and in later `sync.check`s.

   So an agent can keep the person's Studio edit (write Studio's text to the file), keep its own text, or write a merge, and the sync tool moves it; BetterStudio still never writes `Source` (0009 rule 1). **`sync.check` v1's output** gains an optional `studio_revision` on each file whose script it read (an added optional output field keeps the operation's version, the way 0005 rule 8 treats an added optional result field).

### In doubt

9. **What marks an instance in doubt, and what it keeps** (Rik's call; amends 0007 rules 3 and 9). When a `studio.set_properties` write's outcome becomes unknown after its template was sent (the call timed out, its connection broke, the reply raised an error outside the template's own `pcall`s, or the reply didn't parse; 0007 rules 3 and 10), and the recovery readback (rule 12) doesn't settle it, the instance is **in doubt**. Its baseline and current revision are **kept**, not dropped, together with an in-doubt record: the properties the write sent and their values, each property's baseline value, the operation, the error that made it unknown, and when. The revision stays the instance's current revision (it is "the latest known revision", §13.6), but no write may build on it: **a write to an instance in doubt is refused** before anything is sent, `failed`, `stale_revision`, reason `in_doubt`, `current_revision` the kept revision, each sent property with its `baseline` and `sent` value, `next` a `studio.read` of it. A dry run of such a write is refused the same way. **At most one write runs per instance at a time:** the adapter checks the instance again and claims it in one locked step right before it sends the template, so a second write that started before the first was marked in doubt can't slip through. A write that finds another write to the same instance still running is refused the same way before anything is sent, reason `in_doubt` with `cause` `write_in_flight`, listing what the running write is sending (its outcome isn't known yet); a dry run is refused the same way. A write whose own check before sending finds the instance gone, replaced or with changed values while another write holds the claim or the instance is in doubt drops nothing and is refused the same way (reason `in_doubt`; `cause` `write_in_flight` when only the claim is held). *(Clarified 2026-12-17 after the PR 17 re-review; it describes the built behaviour and changes no call of Rik's.)* The claim is released whenever the write ends, including when it is cut off (after the in-doubt mark is set) or its future is dropped. Instances are keyed by `(studio_id, uniqueId)` as before (0007 rule 8), so only that instance is in doubt. *(Added 2026-12-17, before acceptance, after the PR 17 review.)*

10. **What settles it: a read, which says what happened.** The next `studio.read` that reads the instance (with its `uniqueId`; any `properties` filter, since `inspect_instance` returns them all) settles the in-doubt write. For each sent property it compares Studio's live value with the value sent and the baseline value (numbers within float32 precision, as 0007 rule 10's template does), in this order: equal to the sent value is **`landed`**; equal to the baseline is **`not_landed`**, but only when the read starts at least **5 s** after the write was cut off (a cut-off write can land after an early read, D4; Studio answered a write in well under 1 s in every run); anything else is **`changed_by_someone_else`**. A read sooner than 5 s after the cut-off that finds a sent value at its baseline settles nothing: the instance stays in doubt, the read carries no `settled`, and a warning says when a read can settle it. `studio.read` v1's output gains an optional **`settled`**: `{operation, since, error, properties: [{property, sent, baseline, live, outcome}]}`, present only on the read that settled a write. The read then records its values as 0007 rule 9 already says (a new revision if they differ from the baseline, with `changed_since_last_read: true`), and the in-doubt mark is cleared. A read that finds another `uniqueId` at the path (the instance was replaced) can't settle it: the record moves to the lost list (rule 11) with reason `instance_replaced`, and the read reports the new instance as a first read.

11. **The lost list.** When a `studio_id` is dropped (it answers "not connected", or the probe no longer lists it, 0007 rule 6), its baselines are still dropped, but each of its in-doubt records moves to a per-daemon **lost** list instead of vanishing: `{studio_id, path, unique_id, resource, properties: [names], since, reason}`, `reason` `studio_gone` or `instance_replaced`. A cut-off write whose instance's baseline was dropped while it ran has nothing to mark in doubt; its record goes to the lost list with the reason the baseline went (`studio_gone` or `instance_replaced`). *(Clarified 2026-12-17 after the PR 17 re-review.)* Lost entries stay until the daemon stops (at most **100**, oldest dropped first, with a warning in `sync status` when any was dropped), so nobody believes those writes landed. If the same `studio_id` answers again later (0.2 case A saw the id come back after the server was toggled *(diagnostic)*) and a `studio.read` reads the same `uniqueId`, that read settles the lost entry exactly as rule 10 does and removes it. A new `studio_id` never settles a lost entry, even if its instances have the same `uniqueId`s: copies of a place share them (0007 rule 8), and §13.1 says never to assume (rule 14). **"No Studio connected" is a recognised reply.** While Studio's MCP server is turned off, the server process still answers, and every tool call returns "No Roblox Studio instances are connected…" (D2; `list_roblox_studios` returns `{"studios":[]}`). 1.3's error module reports that as `capability_unavailable` with `reply: unrecognised`; from 1.7 it is a recognised reply, `no_studio_connected`, mapped to **`not_connected`** (`retriable: true`), and handled like a `studio_id` missing from a probe's list (0007 rule 6): baselines dropped, in-doubt records moved to the lost list. When the server is turned on again the same `studio_id` comes back with the same `uniqueId`s (D2), so a read settles those entries (above). **Except right after a new `StudioMCP` starts:** Studio takes a moment to attach to a new server process, and until it does, every call answers "No Roblox Studio instances are connected" (the macOS live run, step 3: a read about 1 s after `StudioMCP` was killed). So for a server process the adapter has just started, that reply means "not attached yet": the adapter asks `list_roblox_studios` every 250 ms, up to **5 s** (and never past the time left in the call's phase), until the `studio_id` is listed, then makes the call. Only if it isn't listed by then is the reply handled as above. The same applies to the recovery readback (rule 12). Adding a recognised reply is within 0007 rule 7's error module, not an amendment.

### Reconnect and read back

12. **Inside `studio.set_properties`, once** (Rik's call). When the template call fails in a way that may have sent it (0007's `maybe_sent`: a timeout, or the connection broke after the request was written), or its reply raised an error or didn't parse, the same operation, before answering:
    1. makes the next call, which starts a new `StudioMCP` child if the old one is gone (0007 rule 1: the write is "the next call"), with the contract check of 0007 rule 5; `inspect_instance` must be `matches`, or there is no readback (reason `contract`);
    2. reads the instance back with **one `inspect_instance`** of the tracked path in the same `studio_id`, and, if any sent property still holds its baseline value, **once more 3 s later** (within the budget; the 1.7 diagnostic saw cut-off writes land after a readback 110 ms later, D4). Never `execute_luau` (so recovering adds **no undo waypoint**), no tool outside 0007 rule 4's allowlist, and **never the write again**;
    3. settles each `unknown` change (rule 13), or leaves the instance in doubt (rule 9).

    This happens **once** per operation, within a **recovery budget of 20 s** that the operation's deadline keeps back for it (rule 16): a new child's `initialize` and `tools/list` may take 10 s each (0007 rule 3), and every call in the recovery is capped by the time left. A write that failed before sending (no baseline, the read before sending failed, a launch failure) has nothing to recover and sends nothing more.

13. **How each `unknown` change is settled, and what the result says.** Using the last readback, per property the write sent: the live value equals the value sent: **`verified`**, acknowledgement `readback` (an independent inspection confirmed it, §23, 0005 R7); it equals the baseline: it stays **`unknown`**, because a cut-off write can still land after a readback (D4: two of three writes read back at the baseline and landed afterwards), so a readback never proves a sent write didn't land; anything else: it stays **`unknown`**, and a second error, `stale_revision` with reason `values_changed` and `cause` `recovery`, lists those properties with `baseline`, `sent` and `live`. The result:
    - keeps the **original error** (`timeout` or `not_connected`, or `capability_unavailable` for an unparseable reply) as its first error, so the agent sees what broke;
    - adds **`details.recovery`** to that error: `{state, reason?, server_restarted, readback_ms?}`, `state` one of `settled` (every change is `verified`), `in_doubt` (the readback ran but left a change `unknown`: still at its baseline, other values, or an instance it couldn't trust, rule 14) or `not_attempted` (no readback could run), and `reason` for the last two: `not_landed_yet` (a sent value still at its baseline after the second readback), `deadline` (the budget was gone), `not_connected` (Studio still didn't answer), `studio_gone` (the `studio_id` answers "not connected"; its records go to the lost list), `contract`, `instance_replaced` (rule 14), `values_changed`, `read_failed`;
    - **status** by 0005's rules: `partially_applied` when any change is `verified` (R3), else `failed` (R2: `unknown` isn't applied). The original error is `retriable: false` whenever any change is `unknown`: the same request is never simply sent again (rule 22);
    - **revision:** when `state` is `settled` and at least one change is `verified`, the readback's values become the baseline and a new revision is issued (`revision_after`, acknowledgement `readback`, 0007 rule 9: independent inspection confirmed it); otherwise there is no `revision_after` (R12) and the instance is **in doubt** (rule 9) with its kept revision.

    The front doors map these as 0008 rule 6 already says (any `unknown` or `partially_applied`: exit 4; `failed` with `timeout`: exit 1; `failed` with `not_connected`: exit 7).

14. **Identity across a reconnect** *(diagnostic)*. The recovery readback, and a read that settles an in-doubt write, trust that they see the same instance only when **all** hold: the call in the same `studio_id` answered (not "not connected"); `inspect_instance` returned exactly one instance at the path (not the ambiguous shape, 0007 rule 8); its `uniqueId` equals the tracked one; and its class is the tracked class. Otherwise nothing is settled: the instance stays in doubt (`recovery.reason` `instance_replaced`), or, if the `studio_id` is gone, its records go to the lost list (rule 11). A reopened place gets a new `studio_id` (0007 rule 6) and is a new Studio, even if its `uniqueId`s match (copies share them, 0007 rule 8; §13.1). If the diagnostic shows that killing `StudioMCP` alone changes `uniqueId`s, no readback after a reconnect can prove identity, and this rule goes back to Rik before stage 4 is built.

15. **Script writes whose Studio connection breaks mid-wait** (amends 0009 rule 9 step 6). While `sync.write_script` waits, a poll that fails because the server process timed out or its connection broke (a `CallError` timeout or disconnect, not a Studio reply) **doesn't end the wait**: the next poll starts a new child (0007 rule 1) and the wait goes on until `wait_seconds` or the deadline (rule 16). A poll whose `studio_id` answers "not connected" (the place closed) ends the wait at once: `partially_applied`, `written`, `not_connected`, as 0009 rule 9's table says. The file is `written` in every case; nothing is ever written to the file twice.

### Deadlines

16. **Every changing operation declares a deadline, and the daemon answers by then** (Rik's call; amends 0006 rule 9's descriptor). `OperationDescriptor` gains **`deadline_seconds`** (an integer, optional in the type): the longest the operation can take for any input, measured by the daemon from when the handler starts. The registry refuses at startup to register an operation whose side effects aren't `read_only` without one; a read-only operation may leave it out. Values:

    | Operation | `deadline_seconds` | Notes |
    |---|---|---|
    | `studio.set_properties` | **60** | The calls up to and including the template get the time until 40 s; the 20 s after are the recovery budget (rule 12), which the readback after a landed write may also use |
    | `sync.write_script` | **55** | Its own deadline is **25 s plus its `wait_seconds`** (the descriptor gives the most, at the 30-second maximum): the Studio check before the write gets at most 10 s, the write itself is local, the wait polls as 0009 rule 9 says, and the last poll's call is capped so the answer is ready at the deadline |
    | `daemon.shutdown` | **15** | 0006 rule 5's 10 s for in-flight requests, plus margin |
    | Read-only operations that call Studio: `studio.probe`, `studio.read`, `sync.check`, `sync.read_script` | **30** | Optional for a read-only operation, but each declares one, so the front doors wait it plus 10 s (rule 18) |
    | Other read-only operations: `daemon.status`, `daemon.operations`, `project.info`, `sync.status` | **10** | Local only |

    **Each Studio call inside an operation gets `min(30 s, time left)`** (and `initialize` and `tools/list` `min(10 s, time left)`), where "time left" runs to the end of the phase the call belongs to; a call that can't start with at least 1 s left isn't sent. **At the deadline** the operation reports what it knows by its own rules: nothing sent yet is `failed` with `timeout` (`retriable: true`), every change `planned`; a template sent with no answer is `unknown` and recovered as rule 12 says; a landed write whose readback ran out of time stays `synced` with a warning (0007 rule 11); a script write not yet synced is `partially_applied`, `written`, `timeout` (0009 rule 9). The dispatcher doesn't cut a handler that overruns (cutting a write would make its outcome unknown with no one to settle it): it logs the overrun, which is a bug.

17. **The daemon's run** (Rik's call; amends 0006 rule 4's `welcome` and 0007 rule 9). The daemon makes one **`daemon_run`** when it starts: a v4 UUID as 32 lowercase hex digits, no dashes. The Studio adapter is given it and uses it as the `<run>` of every revision (`studio:<run>:<n>`), so a revision names the daemon run that issued it, and `daemon_restarted` (rule 3) is a string comparison. It appears in the **`welcome`** (a new field; older clients ignore it, so `protocol_version` stays `1`; a front door that reads a `welcome` without it treats every reconnect as a new run), in `daemon.status`' output and in `sync.status`' output (added optional fields; versions unchanged). It is never persisted.

18. **The front doors wait the operation's deadline.** For a request to an operation whose descriptor has `deadline_seconds`, the CLI and the MCP server wait **`deadline_seconds` + 10 s** for its result; for one without, the usual 30 s (`client::DEFAULT_TIMEOUT`). Both already have the descriptors (`op run` and the MCP server read `daemon.operations`). This replaces 1.6's `frontdoor::read_timeout` special case for `sync.write_script`, which is deleted. So a hung Studio ends in the daemon's own answer; a front door's "outcome unknown" now means the daemon itself is gone or stuck.

### Agents and a broken daemon connection

19. **The MCP server's resend rule** (Rik's call; amends 0008 rule 12). Read-only calls and dry runs keep 0008 rule 12's rule (sent once more on a new session if the connection closed before any answer; a dry run applies nothing, and 0006 rule 10 doesn't check keys for one). For a **changing** call (side effects not `read_only`, in a `read_write` session, not a dry run):
    1. The MCP server sends it with an **idempotency key**: the agent's `idempotency_key` if given, otherwise one it makes (`mcp-` and a v4 UUID's 32 hex digits).
    2. If the connection breaks after sending, or no answer comes within the deadline (rule 18), it closes that connection and opens a new session (as 0008 rule 12 already does after a restart), and compares the new `welcome`'s `daemon_run` with the one it had:
       - **Same `daemon_run`:** it sends **the same request again, with the same key**. 0006 rule 10 answers a finished key with the first result (the key's comparison ignores `session`, and the MCP server's new session has the same access and scope), which it returns as the call's result. While the first is still running the daemon answers `invalid_request` with `retriable: true` and `details.reason` `idempotency_key_running`; the MCP server waits 1 s and asks again, until one more `deadline_seconds` + 10 s have passed, and at most 3 reconnects in all. The daemon runs a request whose connection closed to the end and records its key (handlers run to completion on the blocking pool), so the answer is there to find.
       - **Another `daemon_run`** (or none): it **never sends the request again** (keys are gone, 0006 rule 10). It returns `not_connected` with "the outcome is unknown: the daemon restarted while this change was running" and a **readback attached** in the error's `details.readback`: the result envelope of `studio.read {studio_id, path, properties: [the names written]}` for `studio.set_properties`, or of `sync.check {studio_id?, paths: [path]}` for `sync.write_script`, run read-only in the new session. Another changing operation (none yet) gets no readback. If the readback fails, its error is attached instead.
       - **No daemon answers:** `not_connected`, outcome unknown, no readback.
    3. In every case the error says the outcome is unknown and names the read (exit 4's meaning, 0008 rule 6), unless the first result came back.

    A changing request whose outcome is unknown is never sent again, **except** to the same `daemon_run` with the same idempotency key, which can't run it twice. The CLI never resends (rule 20).

20. **The CLI's exit 4 hint.** The CLI runs one command per process, so it never resends. A changing `op run` whose connection broke or timed out after sending exits **4**, as 0008 rule 6 says, and its hint names the read that settles it, with the request's own input: `betterstudio op run studio.read --input '{"studio_id":…,"path":…}'` for `studio.set_properties`, `betterstudio op run sync.check --input '{"paths":[…]}'` for `sync.write_script` (the 1.6 review's ask), and "read the resource back" for any other. A `stale_revision` result's hint (exit 6) prints the report's `next` the same way.

21. **`sync status`: in doubt and lost.** `sync.status` v2's output gains `daemon_run` (rule 17), **`in_doubt`**: `[{studio_id, path, unique_id, resource, revision, properties, since, error}]` (`revision` the kept revision, `properties` the names sent) and **`lost`**: rule 11's entries. It still never calls Studio (0008 rule 10) and still shows nothing as synced or verified that no operation acknowledged (§23). After a daemon restart both lists are empty, so the human text of `betterstudio sync status` always says what they cover: "in doubt and lost: this daemon run only (started <time>); nothing from before it is known". Persisting in-doubt and lost marks across a restart is 1.8's.

### Proof

22. **Never twice.** Nothing in 1.7 sends a changing request to Studio, or writes a file, a second time after its outcome became unknown: the recovery reads, the MCP server resends only under rule 19's same-run key, the CLI never resends, and nothing retries after a daemon restart, ever. Every test that breaks or restarts something checks, from the fake server's log (`luau set_properties` lines) or the file's write count, that nothing was applied twice.

23. **The gate suite.** Phase 1's "disconnect and conflict tests" are two files, run on Windows and macOS by CI against 1.3's fake Studio server (with stage 4's new scenarios), each test naming the case below:
    - **`core/tests/conflict_reconnect.rs`** (adapter and daemon):
      - **C1** a person's edit between the read and the write: `stale_revision`, report `values_changed` naming the property with its baseline and live value, `next` `studio.read`; nothing applied (§13.6 "stop the mutation and present a conflict"; §23 "stop stale agent mutations").
      - **C2** an `expected_revision` from before a daemon restart: `daemon_restarted` (§23 "check conflicts before mutation").
      - **C3** a write with no read: `no_baseline`; a moved revision: `revision_moved`.
      - **C4** the instance deleted, or recreated with another `uniqueId`: `instance_replaced` (§23 "detect deletion, recreation and ambiguous matches; require resolution").
      - **C5** a script edited in Studio: `studio_differs`, report with both revisions and no text; `sync.read_script` shows both sides; `sync.write_script` with `expected_studio_revision` goes through and syncs; with a stale one it is refused (§23 "require resolution rather than assuming identity").
      - **C6** a file changed under the agent: `file_changed` (§23 "for filesystem conflicts, use normal Git workflows": BetterStudio reports, never merges).
      - **R1** a write that applies and then hangs: recovery reads back, the change is `verified`, `recovery.state` `settled`, `revision_after` present, one `luau set_properties` in the log (§13.6 "reconnect and read back actual state").
      - **R2** a write that applies and then dies: the same, with `server_restarted: true`.
      - **R3** a write that dies after sending but before applying: the change stays `unknown`, `recovery.state` `in_doubt` with `not_landed_yet` after two readbacks, `retriable: false`, never resent; a `studio.read` 5 s later settles `not_landed` (rule 10), and the same request then succeeds. A write that fails before sending (launch failure) is `planned`, `retriable: true`, nothing recovered.
      - **R4** Studio still gone during the recovery: `in_doubt`; the next write refused `in_doubt`; a read after Studio is back settles `landed` (§13.6 "preserve the latest known revision and any partial effects").
      - **R5** a person's edit lands between the cut-off and the recovery readback: `unknown` with `values_changed`; in doubt; a read settles `changed_by_someone_else`.
      - **R6** the server comes back with a new `studio_id` (a reopened place): the record goes to the lost list; `sync.status` shows it; the new Studio has no baseline.
      - **R7** the instance's `uniqueId` changes across the restart: in doubt, `instance_replaced`.
      - **R8** a hung Studio: `studio.set_properties` answers within its deadline (tests shorten the deadlines and call caps through the adapter's config).
      - **R9** a script write whose server dies mid-wait: the next poll reconnects and the change reaches `synced`; the file written once.
      - **R10** while Studio is gone, `sync.status`, `sync.check` and `sync.read_script` still answer (§13.6 "keep read-only functions working").
    - **`sdk/cli/tests/reconnect.rs`** (front doors):
      - **F1** the MCP server's connection breaks after a changing call is sent, same daemon: it resends with the same key and returns the first result; one write in the log.
      - **F2** the daemon is killed mid-write and restarted: no resend; "outcome unknown" with the readback attached; one write in the log or file.
      - **F3** a read-only call whose connection broke is sent once more.
      - **F4** the CLI's broken changing `op run`: exit 4, the hint names `studio.read` or `sync.check`; never resent.
      - **F5** `daemon_run` is the same across a reconnect and new after a restart.
      - **F6** a `sync.write_script` with `wait_seconds` 30 against a Studio that never syncs answers `partially_applied` with `timeout` from the daemon, not the client's "outcome unknown".
      - **F7** `sync status` shows `in_doubt` and `lost`, and after a restart shows neither and says so.
      - **F8** the CLI and the MCP server give equal envelopes for `sync.read_script` and for a conflict (0008 rule 14).

    Each test uses its own `BETTERSTUDIO_DAEMON_ADDR` and a drop guard that stops everything it started, including anything it killed and started again, and kills only processes it started, by their handle.

24. **What 1.7 leaves to later IDs.** Persisting revisions, baselines, in-doubt and lost marks, idempotency keys and evidence across a daemon restart (1.8: after a restart everything is simply unknown, and BetterStudio says so); a stable ID mapping across places, renames and moves (1.8); the resend rule for a second client (1.9 follows rule 19); a write queue or fair ordering for several agents (1.10: 1.7 keeps 1.6's per-project write lock); whole-instance property diffing (1.11: the report compares only the properties a write named); Git merges or any Git write (§23: BetterStudio reports, the person or agent runs Git); three-way merging of script text (an agent merges; BetterStudio shows both sides and checks revisions); retrying a changing request automatically after a daemon restart, ever; choosing a Studio for the person after a reopen (`connect` asks again, §13.1; a remembered `studio_id` Studio no longer knows keeps failing with exit 7, as 1.4 built); recovering any operation other than `studio.set_properties` within itself.

### Amendments to apply on acceptance

*Applied 2026-12-17, when Rik accepted this record. The headers as written in 0007, 0008 and 0009 also name the rules added after the PR 17 review (0007 rules 6, 8 and 12; 0008 rules 3 and 8; 0009 rule 11).*

Each is written in Rik's format (0007 rules 5, 6 and 13): a header line added to the older record, and each changed sentence replaced in place with an inline note keeping the original text. `<date>` is the day this record is accepted.

- **[0006](0006-core-daemon-and-channel.md).** Header: "- **Amended <date> by [0010](0010-conflict-and-reconnect.md) rules 16 and 17 (accepted by Rik, <date>):** the `welcome` gains `daemon_run` (rule 4), and each operation's descriptor gains `deadline_seconds`, required for every changing operation (rule 9). The edited sentences are marked."
  - **Rule 4**, item 2, the `welcome`'s field list: "… `max_frame_bytes`, `roots_outside_project` (the project's extra roots outside its folder, for the client to show the person, rule 6) and `daemon_run` (the daemon's run, a v4 UUID made when it starts, which also names every Studio revision it issues; a client compares it across reconnects to tell a broken connection from a restarted daemon, decision 0010 rules 17 and 19). *[Updated <date> by decision 0010 rule 17, accepted by Rik. The original text was: "… `max_frame_bytes` and `roots_outside_project` (the project's extra roots outside its folder, for the client to show the person, rule 6)."]*"
  - **Rule 9**, the descriptor's list: "Every operation is registered once, with name, version, a one-line description, side effects, duration class (`instant`, `seconds`, `minutes`), a cost note, whether an interactive editor is needed, the access it needs and whether it needs approval (both derived from its side effects), a deadline in seconds by which the daemon answers (`deadline_seconds`; required for every operation that isn't `read_only`, decision 0010 rule 16), and its typed input and output … *[Updated <date> by decision 0010 rule 16, accepted by Rik. The original text was: "… whether it needs approval (both derived from its side effects), and its typed input and output …"]*"
- **[0007](0007-studio-adapter.md).** Header: "- **Amended <date> by [0010](0010-conflict-and-reconnect.md) rules 9–14 and 17 (accepted by Rik, <date>):** a write whose outcome is unknown no longer drops the instance's baseline: the write reconnects and reads back within the same operation, and if that doesn't settle it, the instance is kept in doubt with its last known revision until a read settles it. Revisions use the daemon's run. `studio.read` gains `settled`; the write template's ambiguous refusal becomes a conflict. The edited sentences in rules 3, 6, 8, 9 and 12 are marked."
  - **Rule 3**, the timed-out write: "A **timed-out write**: the adapter can't tell whether Studio applied it, so every change the write sent is `unknown`, every change it hadn't sent yet is `planned`, the error is `timeout` and there is no `revision_after` (0005 R12). Within the same operation the adapter then starts a new connection and reads the instance back once (decision 0010 rules 12–14), which turns each `unknown` change into `verified` where the readback confirms it; what that readback can't settle stays `unknown`, and the instance's baseline and revision are kept and marked in doubt (decision 0010 rule 9), so its next write is refused until a `studio.read` settles it. A dropped connection partway through a write is the same with `not_connected`. *[Updated <date> by decision 0010 rules 9 and 12, accepted by Rik. The original text was: "every change the write sent is `unknown`, every change it hadn't sent yet is `planned`, the error is `timeout`, there is no `revision_after` (0005 R12), and the baseline of that instance is dropped (rule 9), so the next write needs a fresh `studio.read`."]*"
  - **Rule 9**, the run: "… where `<run>` is the daemon's run (`daemon_run`, a v4 UUID, 32 lowercase hex digits, no dashes, made when the daemon starts and given to the adapter; an adapter made outside a daemon, as in its own tests, makes its own) … *[Updated <date> by decision 0010 rule 17, accepted by Rik. The original text was: "where `<run>` is a v4 UUID (32 lowercase hex digits, no dashes) made when the adapter starts"]*"
  - **Rule 9**, what issues a revision, a new bullet: "a recovery readback or a read that settles an in-doubt write and finds a sent value landed (decision 0010 rules 10 and 13): independent inspection confirmed it. *[Added <date> by decision 0010 rule 13, accepted by Rik. This bullet is new; there was no original text.]*"
  - **Rule 9**, when a baseline is dropped: "… when: its `studio_id` gets the "not connected" reply or is missing from a probe's list (rule 6), its in-doubt writes moving to the lost list (decision 0010 rule 11); a write on it stopped with `stale_revision` (someone else changed it). A write whose outcome stays unknown keeps the baseline and marks it in doubt instead (decision 0010 rule 9). *[Updated <date> by decision 0010 rules 9 and 11, accepted by Rik. The original text was: "its `studio_id` gets the "not connected" reply or is missing from a probe's list (rule 6); a write on it timed out, lost its connection or ended with any change `unknown` (rule 3); a write on it stopped with `stale_revision` (someone else changed it)."]*"
  - Rule 6's sentence on filling `studio_id` gains `sync.read_script` beside `sync.check` and `sync.write_script`, marked the same way (the amendment to 0009 rule 12 below).
  - **Rule 8**, the ambiguous path: a new last sentence: "A write whose template finds the path ambiguous is refused as a conflict instead: `stale_revision`, reason `instance_replaced`, `cause` `ambiguous` (decision 0010 rules 2 and 4); `studio.read`'s ambiguous refusal stays `invalid_request`. *[Added <date> by decision 0010 rule 4, accepted by Rik. Before it, the template's refusal was `invalid_request` like a read's.]*"
  - **Rule 12**'s table, `studio.read` v1's output gains "`settled?` (present only on the read that settled an in-doubt write, decision 0010 rule 10)", marked with the original text kept.
- **[0008](0008-cli-and-mcp-server.md).** Header: "- **Amended <date> by [0010](0010-conflict-and-reconnect.md) rules 18–20 (accepted by Rik, <date>):** a changing MCP call whose connection broke is sent again only to the same daemon run, with the same idempotency key; after a restart it is never resent, and a readback is attached. The front doors wait each operation's deadline. `op run` runs the newest version of an operation by default. The edited sentences in rules 3, 8 and 12 are marked."
  - **Rule 12**, the changing call: "A **changing** one (in a `read_write` session, not a dry run) is sent with an idempotency key (the agent's, or one the server makes). If its connection breaks or it gets no answer within the operation's deadline plus 10 s, the server opens a new session and compares the `welcome`'s `daemon_run`: with the same run it sends the same request again with the same key, which the daemon answers with the first result (0006 rule 10), waiting while the first is still running; with another run it never sends it again, and its result is an error with `not_connected` whose text says the outcome is unknown and the change may have applied, with a readback attached (`studio.read` of the written properties, or `sync.check` of the script file; decision 0010 rule 19). *[Updated <date> by decision 0010 rule 19, accepted by Rik. The original text was: "A **changing** one (in a `read_write` session) is **never sent again**: its result is an error with `not_connected` whose text says the outcome is unknown, the change may have applied, and to read back with `scene_read` before trying it again (exit 4's meaning, rule 6)."]*" The next sentence becomes "The server's instructions to its client say the same: only the read-only tools may simply be called again; the server itself resends a change only to the same daemon run with the same key."
  - **Rule 8**'s filling sentence gains `sync.read_script`, marked as for 0007 rule 6.
  - **Rule 3**'s `op run` row in the command table: `--version` defaults to the newest version the daemon lists for the operation (decision 0010 rule 8), marked the same way, the original text kept.
- **[0009](0009-script-sync.md).** Header: "- **Amended <date> by [0010](0010-conflict-and-reconnect.md) rules 8, 15 and 18 (accepted by Rik, <date>):** `sync.write_script` v2 takes `expected_studio_revision` to resolve a Studio conflict the agent has seen; its wait survives a broken server connection; the front doors wait its descriptor's deadline instead of a special case; `studio_id` is filled for `sync.read_script` too. The edited sentences in rules 9, 11 and 12 are marked."
  - **Rule 9 step 3**, a new last sentence: "When the request gives `expected_studio_revision` (`sync.write_script` v2) and Studio's text revision equals it, this check passes even though Studio differs from the file; if it differs, or Studio can't be read, the write is refused and nothing is written (decision 0010 rule 8). *[Updated <date> by decision 0010 rule 8, accepted by Rik. The original text was: "Resolving a conflict is 1.7's."]*"
  - **Rule 9 step 6**, the wait: "… The wait ends at the first readback that starts after the deadline. A readback that fails because the server process timed out or its connection broke doesn't end the wait: the next one starts a new server (0007 rule 1); one whose `studio_id` answers "not connected" ends it (decision 0010 rule 15). … The front doors wait for a `sync.write_script` result for its descriptor's `deadline_seconds` plus 10 s (decision 0010 rules 16 and 18), and the daemon answers by 25 s plus its `wait_seconds`, so a write at the 30-second maximum answers `partially_applied` with `timeout` instead of the client giving up first. *[Updated <date> by decision 0010 rules 15, 16 and 18, accepted by Rik. The original text was: "The front doors wait for a `sync.write_script` result for their usual 30 s **plus** its `wait_seconds` (left out counts as 30), so a write at the 30-second maximum answers `partially_applied` with `timeout` instead of the client giving up first (updated 2026-12-16 after the PR 16 review)."]*"
  - **Rule 11**'s table: the `sync.write_script` v1 row becomes v2, its input gaining "`expected_studio_revision?` (a Studio text revision, decision 0010 rules 6 and 8)"; `sync.check`'s output gains "`studio_revision?` on each file whose script was read"; `sync.status`' output gains "`daemon_run`, `daemon_started`, `in_doubt` (instances with a write in doubt) and `lost` (the lost list, decision 0010 rule 11)". Each cell marked with the original text kept.
  - **Rule 12**: "The front doors fill it from `.betterstudio/studio.json` when left out for **`sync.check`, `sync.read_script` and `sync.write_script`, by name** … *[Updated <date> by decision 0010 rule 7, accepted by Rik. The original text was: "for **`sync.check` and `sync.write_script`, by name**"]*"

### Calls that are Rik's

Each is a default; Rik answers yes or a change. Options for each are under "Options considered".

- **The conflict report** (rules 1–5): `stale_revision` with one typed report in `details`, nine reasons, a `next` read; 1.3's `details.reason` names change, the old one kept as `cause`. Default: yes.
- **Resolving a script conflict** (rules 6–8): `sync.read_script` v1 shows both sides; `sync.write_script` v2's `expected_studio_revision` lets a write through when Studio still holds exactly what the agent saw; v1 removed. Default: yes.
- **In doubt instead of dropped, and the lost list** (rules 9–11; amends 0007 rules 3 and 9). Default: yes.
- **Reconnect and read back inside the write, once, with a 20 s budget** (rules 12–14). Default: yes.
- **Deadlines: 60 s for `studio.set_properties`, 25 s plus `wait_seconds` (55 s at most) for `sync.write_script`; front doors wait 10 s more** (rules 16, 18; amends 0006 rule 9 and 0009 rule 9). Default: yes.
- **`daemon_run` in the `welcome`, and the MCP server resending a change only to the same run with the same key** (rules 17, 19; amends 0006 rule 4 and 0008 rule 12). Default: yes.
- **A new reason, `instance_replaced`**, for an instance gone, recreated or now ambiguous at its path, which the plan's list didn't name (rule 3). Default: yes.

### Questions this record answers

| Question | Asked by | Answered in |
|---|---|---|
| Stop a change if the expected revision moved | roadmap 1.7, §13.6 | Rules 1–4 |
| After a disconnect, read back the real state before continuing | roadmap 1.7, §13.6 | Rules 9–15, 19 |
| "Present a conflict" | §13.6 | Rules 1–5 |
| Preserve the latest known revision and any partial effects | §13.6 | Rules 9, 11, 13 |
| Keep read-only functions working when a dependency is unavailable | §13.6 | Rules 7, 21; case R10 |
| Check conflicts before mutation; compare property-level baselines | §23 | Rules 2, 4 |
| Record a new revision only on acknowledgement or independent inspection | §23, 0005 R6, R11 | Rules 10, 13 |
| Detect deletion, recreation and ambiguous matches; require resolution rather than assuming identity | §23 | Rules 3, 10, 11, 14 |
| For filesystem conflicts, use normal Git workflows | §23 | Rules 3, 24 |
| Stop stale agent mutations after a human edit | §23 | Rules 3, 4, 8 |
| Idempotency keys for retriable actions; never retry unsafe ones automatically | §13.3, 0005 rule 2 | Rules 19, 20, 22 |
| Conflict handling beyond reporting `stale_revision` and `unknown`; reconnect-then-readback | 0007 rule 13, 0008 rule 15 | Rules 1–15 |
| Resolving a script conflict | 0009 rules 9, 16 | Rules 6–8 |
| A daemon-side deadline instead of the front doors' special case | PR 16 review | Rules 16, 18 |
| A hint naming `sync.check` for a broken script write | PR 16 review | Rule 20 |
| Revisions unambiguous across restarts without persisting | 0003 rule 8 | Rules 6, 17 |
| The disconnect and conflict tests of Phase 1's gate | `roadmap/phases/phase-1-core-service.md` | Rule 23 |

## Options considered

- **How a conflict is shown** (Rik's call)
  - **A. A new error code `conflict`.** Not chosen: 0005 chose one code per fact, and `stale_revision` already means "a conflict, the mutation stopped"; a new code also bumps `envelope_version` (0005 rule 8).
  - **B. Free-form `details` per operation, as today.** Not chosen: an agent would learn one shape per path, and the paths already disagree (`expected` versus `expected_revision`).
  - **C. One typed report in `details`. Chosen** (rules 1–5).
- **Resolving a script conflict** (Rik's call)
  - **A. Report only; a person fixes it by hand.** Not chosen: an agent could never get past `studio_differs`, and the person has to find what differs.
  - **B. A `--force` that skips the Studio check.** Not chosen: it overwrites what nobody has seen, the exact case §23 says to stop.
  - **C. Show both sides (`sync.read_script`) and let the write name the Studio text it saw (`expected_studio_revision`). Chosen** (rules 6–8): the write still refuses if either side moved again.
- **A cut-off write** (Rik's call)
  - **A. Keep today's drop.** Not chosen: the next read can't tell the agent whether its own write landed, against §13.6's "preserve the latest known revision".
  - **B. Keep the baseline, mark the instance in doubt, refuse writes until a read settles it. Chosen** (rules 9–11).
- **When to read back** (Rik's call)
  - **A. Leave every recovery to the agent's next read.** Not chosen: the agent sees `unknown` and has to know to read; most cut-offs can be settled at once.
  - **B. Retry the write.** Not chosen: it may have landed; a second send can stack two undo steps or overwrite a person's edit.
  - **C. Reconnect and read back once, inside the write. Chosen** (rules 12–14), with B's danger ruled out by rule 22.
- **Deadlines** (Rik's call)
  - **A. Keep one 30-second client timeout and per-call Studio timeouts.** Not chosen: a write makes three calls, so a hung one at 29 s still loses the answer.
  - **B. Raise the client timeout alone.** Not chosen: the daemon could still take longer.
  - **C. A deadline per operation in its descriptor, the daemon answering by it, the front doors waiting 10 s more. Chosen** (rules 16, 18).
  - For `sync.write_script`'s descriptor: a fixed 55 s (the most any input needs) was chosen over a per-input formula in the descriptor, so the front doors need no special case at all.
- **Resending after a broken connection** (Rik's call)
  - **A. Never resend (today's rule).** Safe, but every broken change stays unknown even when the same daemon holds the answer.
  - **B. Resend after a restart with `expected_revision` as the guard.** Not chosen: a write sent with no `expected_revision` would run twice, and after a restart every revision is from the old run anyway.
  - **C. Resend only to the same `daemon_run` with the same key; after a restart, never, and attach a readback. Chosen** (rules 17, 19).
- **A replaced instance** (Rik's call)
  - **A. Report it as `revision_moved`.** Not chosen: the agent's next step differs (the instance it read is gone; a read finds a new one, with a new resource ID), and §23 asks for deletion and recreation to be detected as such.
  - **B. A reason of its own, `instance_replaced`. Chosen** (rule 3).

## Consequences

- **Easier:** an agent that hits any conflict gets one shape that says what it expected, what is there now, why, and which read settles it; a script conflict can be resolved by an agent without a person editing by hand; a cut-off write usually comes back already settled, and when it can't, the instance says so instead of silently forgetting; a hung Studio ends in the daemon's own answer; the MCP server recovers the real result after a broken connection to the same daemon, and after a restart gives a readback instead of a bare "unknown"; 1.8 gets the in-doubt and lost records to persist, and 1.10 a conflict report to queue against.
- **Harder:**
  - Clients that matched 1.3's `details.reason` values (`revision_mismatch`, `conflict`, the instance reasons) must read `reason` (new names) or `cause` (the old ones).
  - The adapter holds more state per instance (the in-doubt record) and a lost list per daemon, all in memory and gone at a restart.
  - `studio.set_properties` can take up to 60 s in the worst case instead of failing at 30 s, and the front doors wait 70 s.
  - The MCP server now keeps state across reconnects (the last `daemon_run`, keys of calls in flight).
  - An in-doubt instance blocks writes until someone reads it; an agent that ignores `next` is stuck.
  - Identity across a reconnect leans on `uniqueId` surviving a `StudioMCP` restart, which the diagnostic must show *(diagnostic)*.
  - Removing `sync.write_script` v1 breaks a client that pins version 1.

### Revisit if

Write a superseding record if any of these happen:

- Studio's MCP server gains a way to cancel or confirm a call (a request ID it reports on, or compare-and-set): the readback could ask instead of infer.
- `uniqueId` turns out not to survive a `StudioMCP` restart (D1), or the `studio_id` does survive a place being reopened (D3).
- 1.8 persists revisions: in-doubt and lost marks then survive a restart, and `daemon_restarted` may become rarer.
- 1.10 adds a write queue: conflicts between agents may be ordered instead of refused.
- MCP clients start resending calls themselves, so a call may arrive twice from the client side.
- A recovery budget of 20 s proves too short (D6) or the 60-second deadline too long for agents in use.
