# Stage 4 · The daemon and Studio: in doubt, reconnect, read back, deadlines

- **End-user goal:** when Studio stops answering in the middle of a write, BetterStudio reconnects, reads the instance back and reports what really happened; when it can't, it keeps the instance in doubt with its last known revision and refuses to build on a guess until a read settles it; and every changing operation answers before the front door gives up, so a hung Studio never ends in "outcome unknown" from the client.
- **Validation:** against the fake server's new failure scenarios, a write cut off after sending ends with each change settled (`verified` or `planned`) and `details.recovery` `settled` when the server comes back with the same `studio_id` and `uniqueId`, and with the instance in doubt (`recovery` `in_doubt`) when it doesn't; a write to an instance in doubt is refused with reason `in_doubt` until `studio.read` reports `settled`; a hung Studio call ends in the daemon's own result by the operation's deadline; and no recovery calls `execute_luau`.
- **Testing layer:** AUTONOMOUS (Windows and macOS through CI).
- **Depends on:** stages 1, 2 (Phase 2.3's findings decide identity and the recovery budget) and 3 (conflict reports).

---

## Phase 4.1 · Fake server: cut-off writes and restarts

**Goal:** the fake server can fail every way 0010's rules talk about, and its world survives its own restart.

**Deliverables:**
- In `adapters/studio/tests/support/fake_studio_mcp.rs` (extended, not copied): an optional world file (`BETTERSTUDIO_FAKE_STATE`) the fake loads at start and saves after every change, so a new fake process after a kill sees the same values and `uniqueId`s; scenarios `write_applies_then_hangs`, `write_applies_then_dies`, `write_dies_before_apply`, `restart_same_id` (after its first exit, the next process lists the same `studio_id`), `restart_new_id` (a reopened place: new `studio_id`, same `uniqueId`s, as 0.6 saw for copies, unless 2.3 found otherwise), `restart_new_unique_id` (same `studio_id`, the instance at the path has another `uniqueId`), `edit_during_recovery` (a person's value lands between the cut-off and the next process's first read), and `slow_reply_ms=<n>` for deadline tests; header comment updated
- Each scenario's behaviour shown by a small test of the fake itself

**Test case (Claude-driven):**
- *Setup:* none.
- *Action:* `cargo test -p betterstudio-adapter-studio --locked fake_`.
- *Expected:* one passing test per new scenario.
- *Pass signal:* `0 failed`, and the names listed in the report cover every scenario above.

**Completion criteria:**
- [x] Test passes
- [x] The fake still writes nothing but protocol frames to stdout
- [x] Every test that starts a fake stops it and checks it's gone (its `pid` log line)

**Status:** [x]

**Notes:**

---

## Phase 4.2 · In doubt: keep the last known revision, refuse writes until a read

**Goal:** an unknown outcome is remembered, not forgotten.

**Deliverables:**
- `adapters/studio/src/revisions.rs`: a tracked instance can be **in doubt**, holding its last baseline, last revision, the values the unknown write sent and when; 0007 rule 9's drop on an unknown write becomes this mark (0007 rules 3 and 9 as 0010 amends them); a write's `stale_revision` drop and a gone `studio_id`'s drop stay drops, and a gone `studio_id`'s in-doubt writes move to the **lost** list (kept in memory until the daemon stops, capped at 1,000 entries, oldest first out, with a warning when one is dropped)
- `studio.set_properties` on an instance in doubt: refused before any Studio call, `stale_revision`, report reason `in_doubt` with the unsettled properties and `next` = `studio.read`
- `studio.read` v2: output gains `settled` (present only when the read settles an in-doubt instance: per property `landed`, `not_landed` or `changed_by_someone_else`, with the sent, baseline and live values); the read clears the mark and issues a revision per 0007 rule 9. v1 removed (0008 rule 13); schemas regenerated in a `mechanical:` commit
- Tests (fake server, `write_hang`, `write_dies`, `write_garbage` plus the new scenarios): the mark after each kind of unknown; the refusal; each `settled` outcome; the lost list after `restart_new_id`; a dry run on an instance in doubt answers the same refusal

**Test case (Claude-driven):**
- *Setup:* the fake server through `BETTERSTUDIO_STUDIO_MCP`.
- *Action:* `cargo test --workspace --locked in_doubt`.
- *Expected:* each case above passes.
- *Pass signal:* `0 failed`, with a test per `settled` outcome named in the report.

**Completion criteria:**
- [x] Test passes
- [x] 0005's checks hold on every result (`validate()` passes; no `revision_after` with an `unknown` change)
- [x] Nothing persisted to disk

**Status:** [x]

**Notes:**

---

## Phase 4.3 · Reconnect and read back inside the write

**Goal:** the write itself recovers when it can.

**Deliverables:**
- `adapters/studio/src/write.rs` and `connection/`: after a `studio.set_properties` whose template was sent and whose answer didn't come (timeout, broken connection, unparseable answer), the adapter, within the recovery budget: starts a new child, runs the contract check, checks the `studio_id` is listed, reads the instance with `inspect_instance`, checks the `uniqueId` at the path is the tracked one, and settles each `unknown` change as 0010 says (`verified` with acknowledgement `readback`, `planned`, or still `unknown` with a `values_changed` report). The result keeps its original error and adds `details.recovery` (`settled`, `in_doubt` with why, or `not_attempted` with why). It never resends the write
- `sync.write_script`: a Studio connection that breaks during the wait doesn't end the wait; the next poll starts a new child (0007 rule 1) and goes on, within the deadline; a test proves it with `die_mid_call` during the wait
- Tests: `write_applies_then_hangs` + `restart_same_id` → change `verified`, `recovery.settled`, instance not in doubt, `revision_after` present; `write_dies_before_apply` + `restart_same_id` → change `planned`, status `failed`, the original error kept; `restart_new_id` and `restart_new_unique_id` → `recovery.in_doubt`; `edit_during_recovery` → change `unknown`, `values_changed` report, instance in doubt; Studio never back → `recovery.in_doubt` with `not_connected`
- A test that reads the fake's log and finds no `luau set_properties` line after the cut-off one, in every case

**Test case (Claude-driven):**
- *Setup:* the fake server with a world file and the new scenarios.
- *Action:* `cargo test --workspace --locked recovery`.
- *Expected:* each case passes; no resend in any log.
- *Pass signal:* `0 failed`, and the no-resend test passes.

**Completion criteria:**
- [x] Test passes
- [x] The recovery uses only `list_roblox_studios`, `inspect_instance` and `search_game_tree` (a test reads the fake's log)
- [x] Every result passes `validate()`

**Status:** [x]

**Notes:**

---

## Phase 4.4 · Daemon-side deadlines

**Goal:** the daemon answers every changing operation by its declared deadline.

**Deliverables:**
- `OperationDescriptor` gains `deadline_seconds` (0006 rule 9 as 0010 amends it), set for every operation (read-only ones too, so a front door never has to guess), shown by `op describe` and in MCP tool descriptions; schemas regenerated in a `mechanical:` commit
- `core/src/dispatch.rs`: each handler runs under its operation's deadline; each Studio call inside it is given `min(30 s, time left)` (0007 rule 3's cap kept); at the deadline the handler answers with what it knows (a changing operation's sent-but-unanswered changes `unknown`, the instance in doubt, error `timeout`); a handler that overruns anyway is answered with `timeout` and its key kept (0006 rule 10)
- `sync.write_script`'s deadline is 25 s plus its `wait_seconds`, and its wait never runs past it; `studio.set_properties`'s is 60 s with the 20-second recovery budget kept back (or as Phase 2.3 revised)
- Tests with `slow_reply_ms` and `hang`: the daemon's answer arrives before the deadline plus 1 s, for both changing operations and for `studio.read`

**Test case (Claude-driven):**
- *Setup:* the fake server with `hang` and `slow_reply_ms`.
- *Action:* `cargo test --workspace --locked deadline`.
- *Expected:* each answer is the daemon's, inside its deadline.
- *Pass signal:* `0 failed`, and each test asserts the elapsed time against the descriptor's `deadline_seconds`.

**Completion criteria:**
- [x] Test passes
- [x] No operation without a deadline (a registry test)
- [x] Tests that wait set short timeouts and deadlines through the adapter's `ConnectionConfig` and however core's tests build a daemon, so CI stays fast; no environment variable in shipped code changes a timeout or deadline unless 0010 names it

**Status:** [x]

**Notes:**

Boss (4.x): built to 0010 where this file differs: lost list at most 100; `studio.read` stays v1 with optional `settled`; a cut-off write is never `planned` after a readback (D4); no readback at all is `not_attempted`; recovery reads with `inspect_instance` only (no `list_roblox_studios`); an overrunning handler is logged, not cut. Every operation has `deadline_seconds` (reads 30 or 10), so the front doors (rule 18) will wait 40 s for a read. Boss re-ran: fmt, clippy clean; workspace 747 passed, 0 failed, 13 ignored; preserve_order 49 passed.
