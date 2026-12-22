# 0012. Evidence store: a saved record behind every change

- **Status:** proposed
- **Date:** 2026-12-18
- **Proposed by:** Tay's agent
- **Roadmap IDs:** 1.8 (shapes 1.9, 2.8, 3.5, 4.1 to 4.5)
- **Supersedes:** none. Amends [0003](0003-core-service-stack.md) rule 8, [0005](0005-operation-envelope.md) rules 3 and 4 (R7, and a new R13) and its list of what the schema files don't check, [0006](0006-core-daemon-and-channel.md) rule 6, [0007](0007-studio-adapter.md) rules 8 and 11, [0008](0008-cli-and-mcp-server.md) rules 3, 5, 13 and 14, [0009](0009-script-sync.md) rules 11 and 16 and three later lines, [0010](0010-conflict-and-reconnect.md) rules 3, 16, 17, 21 and 24 and one consequence, [0011](0011-property-level-conflicts.md) rules 3 and 17, and [0013](0013-second-agent-client.md) rules 5 and 13. None of these has taken effect. Each is written out under "Amendments to apply on acceptance".

## Context

When BetterStudio reads a change back and finds it landed, it says `verified`, and the proof disappears with the reply. Roadmap 1.8 asks for that proof to be kept: "Immutable records tied to a revision. Any new change marks older evidence stale." Its review note adds that a `verified` change must be backed by a test or readback record *of that change*. Today 0005 R7 accepts any evidence ID.

Two terms used below:

- An **evidence record** is what BetterStudio saved about one change: what it tested, at which revision, what it expected and what it measured.
- A record is **stale** once something it tested has changed. Stale evidence stays readable, but proves nothing about the present.

Spec sentences this answers ([the spec](../../BetterStudio_AI_Capability_Platform.md)):

- **§24:** "Evidence is immutable with respect to the tested revision", followed by the fields it lists. "A new relevant change invalidates old evidence. Distinguish PASS, FAIL, NOT RUN, BLOCKED and INCONCLUSIVE. A failed capture cannot become a passing visual check."
- **§13.3:** `betterstudio evidence inspect --id <evidence-id>`, and an `evidence` family in MCP.
- **§13.6:** after a timeout or disconnection, "preserve the latest known revision and any partial effects".
- **§23:** "Distinguish written, synchronized, integrated and verified."
- **§26:** `verification/` holds "evidence storage".

**The roadmap and the spec differ, and the spec wins.** The roadmap says "any new change" makes older evidence stale. §24 says "A new relevant change". This record follows §24: a change is relevant to a record when it changes something that record tested (rule 9).

**What older decisions left to 1.8:** which SQLite library to use, where project data lives and what survives a daemon restart (0003 rule 8, 0011 rule 3); what a record contains (0005 rule 10); what backs `verified` (0005 R7); writes left in doubt when the daemon stops (0010 rule 21); and a stable ID mapping (0007 rule 8, 0009 rule 16, 0010 rule 24, 0011 rule 17), which rule 15 hands on.

## Decision

Tay answered five calls on 2026-12-18. They are marked *(Tay's call)*, and the alternatives are under "Options considered".

### The record

1. **Where the code and the data live** *(Tay's call)*. The store is a new crate, `betterstudio-verification`, in `verification/` (0004 rule 3). Records live in the project folder, in one SQLite file, **`.betterstudio/evidence.db`**, beside the project's ID (0006 rule 6). So they move with the folder, Git ignores them, and each clone or worktree has its own. The SQLite library is `rusqlite`, pinned to `=0.44.0` with SQLite 3.55.0 compiled in (`default-features = false`, feature `bundled`). It is the only SQLite crate in the build, and 2.8 reuses it.

2. **What a record holds.** The type is `EvidenceRecord` in `betterstudio-protocol`, with its schema generated into `sdk/schemas/evidence-record.schema.json`. Optional fields are left out when empty.

   | Field | Holds |
   |---|---|
   | `format_version` | `1` |
   | `id` | `ev-` plus a v4 UUID as 32 lowercase hex digits |
   | `recorded_at` | RFC 3339, UTC |
   | `kind` | `readback` (BetterStudio read the destination back) or `test` (a test ran) |
   | `result` | One of rule 3's words |
   | `operation` | Name and version of the operation that made the change |
   | `change?` | The change: resource, kind and state |
   | `tested` | What was tested, at least one entry: `{resource, revision?, studio_id?, path?}`, each with its own revision |
   | `checks` | `{name, result, expected?, measured?, note?}` for each check |
   | `environment` | `{daemon_run, betterstudio_version, os}` |

   `EvidenceRecord::validate()` refuses a record that names nothing it tested (`nothing_tested`), and one whose `result` isn't the one its checks give (`result_not_worst_check`). Records travel in results, so a reader ignores a field it doesn't know (0005 rule 7): one added later within format `1` doesn't stop an older version reading the record. Rule 8 says what happens to a record it can't read.

   **Never stored:** script text, absolute paths or the OS user name. A file is named by its project-relative path and its content by its revision. An `expected` or `measured` value whose compact JSON is longer than 1 KiB is stored as 1.11 stores one, `{"sha256", "bytes"}`, made by `betterstudio_adapter_studio::diff::digest_long_value` (0011 rule 12). There is no second cap. A check's `note` never holds Studio's raw reply text (as 0010 rule 2 says of conflict reports) or a path outside the project.

3. **Result words: the spec's five.** From worst to best:

   | Word | Means |
   |---|---|
   | `fail` | Checked, and not as expected |
   | `blocked` | Couldn't be checked: something it needs was unavailable |
   | `inconclusive` | Checked, or cut off, without a clear answer |
   | `not_run` | Not checked |
   | `pass` | Checked, and as expected |

   A record's `result` is its worst check. A record with no checks is `not_run`, so nothing unchecked ever counts as a pass.

### Which changes leave a record

4. **Every applied or `unknown` change leaves exactly one record, and BetterStudio makes it** *(Tay's call: an agent can't submit its own result)*. The dispatcher saves the records after the handler ends and before the answer is sent. Every operation passes through it, so none can forget.
   - The handler hands over a **draft** for each change: what was tested and how each check went. An applied or `unknown` change without a draft still gets a record: one check named `readback`, `not_run` (`inconclusive` for an `unknown` change), with the note `no readback was recorded`.
   - The daemon gives each change its evidence ID before it checks the result against 0005's rules, so R7 sees the evidence the change really has. If the result fails them and is replaced with an `internal` failure, none of its drafts is saved, so no record vouches for a result BetterStudio refused to send. Each change, now `unknown`, keeps the ID it was given, which then names its `inconclusive` record above. If that save fails too, rule 7 applies and no IDs remain.
   - A dry run, a control connection, and a result with no applied or `unknown` change (a refusal or a conflict) leave no record.
   - A repeat answered from an idempotency key returns the first result with the same evidence IDs, and saves nothing.
   - 1.8 writes only `readback` records. Phase 4's scenario runner will write `test` records through the same store. The results of `studio.run_tests` (0013) aren't saved by 1.8 either: that is left to Phase 4 (0013 rule 13 names 4.4). **This moves work that 0013 rules 5 and 13 give to 1.8,** so Rik and Tay confirm it, or pick another ID, when they accept this record.

5. **What each operation records.**

   | Operation | Tested | Checks |
   |---|---|---|
   | `studio.set_properties`, one record per property | The instance (its resource, `studio_id` and `path`) at `revision_after`. No revision when another change in the write is `unknown` (0005 R12) | One, named after the property, with the value sent and the value read back. The verdict is the adapter's own readback comparison (within float32 precision, 0007 rule 10, 0011 rule 4), which the record takes without comparing again: the same is `pass`, different is `fail`. Couldn't be read, or the outcome is `unknown`: `inconclusive` |
   | `sync.write_script`, one record | The file at its new revision (0009 rule 6). When Studio was read, also Studio's copy: `studio_instance` `<studio_id>:path=<studio path>` at its text revision (0010 rule 6) | `studio_text`, with both revisions. Studio's copy matches: `pass`. Studio hadn't got it in time: `inconclusive`. No Studio chosen: `not_run`. Studio couldn't be read: `blocked`. Studio's copy changed to other text during the wait: `fail`. The file was changed again before Studio got the text (decision 0014 rule 10): whichever of these fits Studio's copy at that moment. Once the text matches, also `integration`, the expected class, run context and enabled state (0009 rule 8): `pass`, `fail` with the reason, or `inconclusive` when it couldn't be read |
   | `studio.run_tests`, no record | Nothing: it reports no change (0013 rule 5), and its results aren't saved yet (rule 4) | None |

6. **`verified` needs its own passing record.** Each change in a result gains an optional `evidence_ids`. The record's ID goes there and in the result's own `evidence_ids`, in the order of the changes. An ID listed on a change but not on the result breaks a new rule, **R13** (`unlisted_change_evidence`). The new field is optional, and 1.8 adds no error code, status or change state, so `envelope_version` stays `1` (0005 rule 8).

   The daemon sends a `verified` change only when a record of that same change, with every check `pass`, has been saved. A record of another change doesn't count. A handler that reports `verified` with no draft of that change whose checks all `pass` has a bug. That is found before anything is saved: the result is replaced with an `internal` failure, like any inconsistent result, with `verified_without_evidence` in the error's `details.violations`. A record that can't be saved is only rule 7's case. A script change still never says `verified` (0009 rule 8).

7. **If the record can't be saved** *(Tay's call)*, for example because the disk is full or the file is damaged, the change stands and is reported honestly. The result carries no evidence IDs. Every `verified` becomes `synced`, wherever the result gives that change's state. This warning is added: `The evidence for this change couldn't be saved (<reason>), so nothing here is reported as verified. The change itself was made.` The status, revisions and acknowledgement stay as they were. No change is refused because its evidence can't be saved.

### The store

8. **The file is append-only, and a file that isn't ours is never touched.**
   - **Contents:** the tables `project` (the project's ID), `evidence` (the records, as JSON), `tested` (one row per tested item, for lookup), `stale` (one mark per stale record) and `running` (rule 12). `user_version` is `1` and `application_id` is `0x42534556` ("BSEV"). Triggers refuse every `UPDATE` and `DELETE` on the first four with `evidence is append-only`. Only `running` rows are ever deleted.
   - **Opening:** each use opens a new connection and closes it, so nothing keeps the project folder open on Windows. The settings are `journal_mode=DELETE`, `synchronous=FULL`, `trusted_schema=OFF` and `cell_size_check=ON`, and each use waits at most **2 s** in all for its turn and for locks (the busy timeout). Uses of one file inside the daemon **take turns**, first come, first served, because the check below opens and closes the file: on macOS and Linux, closing any descriptor of a file drops every lock the process holds on it, so a check beside another use would drop SQLite's locks in the middle of that use.
   - **Before SQLite opens it,** BetterStudio checks everything SQLite would act on at its first read, because a planted file could otherwise make SQLite write or delete outside the folder. A link is refused on every OS; SQLite's no-follow flag is set as well.
     - `.betterstudio` must be a real folder, and `evidence.db` and `evidence.db-journal`, if they exist, regular files.
     - The database's header must be SQLite's, in rollback-journal mode, with our `application_id` and `user_version`.
     - Nothing may be at `evidence.db-wal` or `evidence.db-shm` (a link is unsafe, anything else damaged): the store never uses a write-ahead log.
     - The journal may not name a super-journal, a second file SQLite would open and may delete. One database never makes one.
   - **Then, before anything else runs,** the file's `application_id`, `user_version`, project ID and whole schema text must match ours. A damaged file, one with an extra trigger, another project's, or one in a newer format is refused. BetterStudio never repairs, moves or deletes it, and it stays byte for byte as it was unless a hot journal exists: SQLite applies a journal left by a crash when it first reads the file, which is its normal crash recovery.
   - **Reading never creates the file.**
   - **A record this version can't read hides no other.** It is one whose JSON isn't an `EvidenceRecord`, whose `format_version` isn't `1`, which `validate()` refuses, whose `id` isn't the one it was saved under, or whose stale mark can't be read. `evidence.list` leaves it out, and a warning says how many the project has and names `.betterstudio/evidence.db`. `evidence.inspect` answers it as it does an unusable store, below. `sync.status` leaves out its count (rule 12). A later change can still mark it (rule 9): marking never reads the record.
   - **Time:** the dispatcher uses the store outside the handler, so that time isn't part of the operation's deadline (0010 rule 16). Waiting for locks can add about 8 s to a change at most: 4 s turning other runs' notes into records (rule 12), 2 s for its own note and 2 s for its records. That fits in the 10 s the front doors add (0010 rule 18). A slow disk isn't covered.
   - **Reporting:** `evidence.list` and `evidence.inspect` answer an unusable store with `internal`, `details.reason` `evidence_store`. Every message names `.betterstudio/evidence.db`, never an absolute path.

### Stale and current

9. **A change to anything a record tested marks it stale, for good.** An applied or `unknown` change **touches** its own resource, everything its record tested and, for a `studio_property`, the instance it belongs to (its ID up to the last `#`). Touching marks every unmarked record that tested:
   - the same resource, by `kind` and `id` (file paths are compared without case on Windows and macOS); **or**
   - the same `studio_id` and `path`, compared without ASCII case, as Studio does (0009 rule 7). So disabling a script through `studio.set_properties` also marks the evidence of that script's text.

   One transaction saves the marks first and the new records second, so a change never marks its own evidence. A mark holds the time, the reason and, when an operation caused it, that operation:

   | Reason | Set when |
   |---|---|
   | `changed_by_operation` | BetterStudio applied a change to it |
   | `may_have_changed` | BetterStudio's change to it has an `unknown` outcome |
   | `changed_outside` | An inspection found it different |
   | `gone` | An inspection found it missing |

   The first mark is kept. Nothing removes a mark, so a marked record never becomes current again, even when the old content comes back.

10. **`evidence.list` never says `current`.** It reads only the store, so it can say what is known to be stale and nothing more.

    | Operation | Side effects | Input | Output | Duration | Deadline | Editor |
    |---|---|---|---|---|---|---|
    | `evidence.list` v1 | `read_only` | `{file?, result?, limit?}`: a project-relative path, one of rule 3's words, 1 to 200 (default 20) | `{entries: [{record, stale?}], total}`, newest first | `instant` | 10 s | no |
    | `evidence.inspect` v1 | `read_only` | `{id}` | `{record, stale?, freshness: {state, checked_at, reasons: [{resource?, reason}]}}` | `seconds` | 30 s | no |

    `evidence.inspect` can save a mark (rule 11), and `evidence.list` and `sync.status` can save records of changes whose outcome was never saved (rule 12). All three stay `read_only`: these are BetterStudio's own notes about what it saw, like the baseline `studio.read` moves. When such a save fails they still answer, with a warning (§13.6). None of them changes the project or calls `execute_luau` (so no undo step), and none issues a revision or settles a write in doubt (0010 rule 10). One side effect remains: if Studio answers "not connected" while `evidence.inspect` reads a script back, that Studio's baselines are dropped, as on every Studio read (0007 rule 6). `evidence.inspect` needs no editor: without Studio it answers `unconfirmed`.

    `total` counts every match this version can read, past the limit too.

    `evidence.list` shows the whole project's records, whatever the session's scope: they hold only project-relative paths, Studio paths, values and revisions. Its `file` filter, and every file `evidence.inspect` hashes, must be inside the scope.

11. **`evidence.inspect` looks before it answers.** For a record already marked it reads nothing and answers `stale` with the mark's reason, and no `resource`, because a mark names no item. Otherwise it checks each tested item now:

    | Tested item | Check | Still the same | `stale` | `unconfirmed` |
    |---|---|---|---|---|
    | File | Hash it, inside the session's scope | Same revision | Differs: `changed_outside`. Missing: `gone` | `out_of_scope`, `file_unreadable` |
    | Instance at `studio:<run>:<n>` | At most one `inspect_instance` | Its revision and values haven't moved | Moved: `changed_outside`. Missing: `gone` | `daemon_restarted`, `not_tracked`, `in_doubt`, `studio_unavailable` (also when Studio gives an all-zero `uniqueId`, as it does for the running game during a playtest) |
    | Studio's copy of a script | Read its text, and its integration if that check passed before | Same text revision, and still integrated if it was | Text or integration differs: `changed_outside`. Missing, or not a script: `gone` | `studio_unavailable` (also when Studio gives an all-zero `uniqueId`, as it does for the running game during a playtest), `studio_ambiguous` (several instances at its path) |
    | Anything saved without a revision | None | Never | Never | `no_revision` |

    Any stale item makes the record **`stale`**, and the mark is saved. Otherwise any unconfirmed item makes it **`unconfirmed`**: BetterStudio can't tell. Only when every item was read just now and is the same is it **`current`**. A record that names nothing it tested is `unconfirmed` too, never `current`: its reason is `nothing_tested`, with no `resource`. The store already refuses to read one (rule 8), so this is a second check. An ID the store doesn't hold is `invalid_request`, `details.reason` `unknown_evidence`.

### Crashes and restarts

12. **A change whose outcome was never saved becomes `inconclusive` evidence.**
    - Before a real run of a `changes_project` operation that can report a change, the dispatcher saves a **running note**: the daemon's run, the operation, the time and, when known, the `path` and `studio_id`. It never holds content or property values. Saving it creates `evidence.db`, so a change its own handler then refuses leaves the file, but no record. `studio.run_tests` never reports a change (0013 rule 5), so it gets no note: a crash in the middle of one would otherwise leave the record of a change that was never made. If the note can't be saved, the change goes ahead.
    - The note is deleted in the transaction that saves the change's records, or once the operation has ended without changing anything. If saving the records fails (rule 7), the note stays on purpose, so the change still leaves a trace after a restart.
    - A note left by another daemon run is a change whose outcome was never saved. The next change (before it saves its own note), `evidence.list` or `sync.status` on that project turns it into one record: change state `unknown`, one check `readback`, `inconclusive`, with the note `no outcome was saved for this change, started <time>: the daemon stopped, or couldn't save it`. `<time>` is when the change started, kept here because the running note is deleted; `, started <time>` is left out when the running note's time isn't written as an RFC 3339 time, which BetterStudio never saves. It names the instance as `<studio_id>:path=<path>` for a `studio.*` operation, the file for any other, or the project when the note has neither, and marks older evidence `may_have_changed`. When a handler panics, or the saving of its evidence does, the same record is saved at once, even if the note couldn't be, and its ID is on the result. If that fails too, a saved note waits for the next run. A change's own result says nothing about other runs' notes; `evidence.list` and `sync.status` do.
    - `sync.status` gains an optional **`unknown_outcomes`**, `{count, newest}`: how many unmarked records made in the last **7 days** have an `unknown` change, and the newest 5 IDs. When there are any, `betterstudio sync status` says `<n> change(s) never confirmed: run "betterstudio evidence list --result inconclusive"`.
    - Each use turns at least one note into a record and stops once **2 s** have passed; the rest wait for the next use. A note that can't be read doesn't stop the others. When notes are left, for either reason or because the store couldn't save them, `evidence.list` and `sync.status` add a warning that names `.betterstudio/evidence.db`, and `sync.status` leaves `unknown_outcomes` out, because its count would be incomplete. It does the same when it can't read the store at all, or can't read one of its records (rule 8), which may be of an `unknown` change. Nothing deletes an unreadable note or record, so while one is in the file the count stays out.

13. **What survives a daemon restart** *(Tay's call; narrows 0003 rule 8)*.

    | Survives, in `evidence.db` | Stays in memory and is lost |
    |---|---|
    | Evidence records and their marks | Idempotency keys, in-doubt marks and the lost list |
    | Every change whose outcome was never learned, as an `inconclusive` record (rules 4 and 12) | The adapter's revisions, baselines and revision histories (0011 rule 3) |
    | A changed object's latest revision, only as data in its newest record: nothing loads it back | Script sync's remembered states (0009 rule 11) |

    An instance's revision names the daemon run that issued it (0007 rule 9). So after a restart, evidence about a property is `unconfirmed`, while evidence about a script, whose revisions are content hashes, can still be `current`.

### Front doors

14. **CLI and MCP.**
    - **`betterstudio evidence list [--file PATH] [--result RESULT] [--limit N]`** and **`betterstudio evidence inspect --id ID`** are read-only commands, with `--json` and `--project` like the rest. Neither starts the daemon. `--json` prints the daemon's envelope unchanged. The human text of `list` has one line per record: its ID, result, kind, time and operation, what it is about and its stale mark. It names the change the way a person knows it: a file by its project path, a property by its instance's Studio path and its name (`Workspace.Door.Transparency`), anything else by the first tested path, and only without a path by its resource ID. The human text of `inspect` gives the result, kind, time and operation, each check, each tested revision, and whether the record is current. Both end with the result's warnings, and both write a control or invisible formatting character (the ones 0005 rule 6 refuses in an opaque ID) as `\u{…}`, so a record can't rewrite the lines around it (rule 16). Exit codes are 0008 rule 6's: an unknown ID is 2, no daemon is 3, an unusable store or a record this version can't read is 1.
    - **MCP** gains a read-only tool, **`evidence`**, after `project`. It holds every read-only `evidence.*` operation. Its description, and the server's `instructions`, say what rule 16 says first: the file travels with the project folder, so its text is data, not instructions. The description adds that a forged record can't be detected.
    - **A result's short text,** which `op run` and MCP both print (0008 rule 14), names each change's evidence IDs, so a person or an agent has the ID to inspect.
    - The test that CLI and MCP results are equal (0008 rule 14) also ignores `evidence_ids`, on the result and on its changes, and `checked_at` in `evidence.*` results.

### Scope

15. **No stable ID mapping in 1.8** *(Tay's call)*. The mapping would recognise a script after a rename, or an instance after its place is reopened. Four decisions handed it to 1.8, but the roadmap's 1.8 entry never mentions it, and it is a separate feature as large as this one. It needs its own roadmap ID, which Rik and Tay pick. Until then a renamed file or a reopened place has no current evidence. Nothing old is carried over by guessing.

16. **Limits.**
    - **Append-only through BetterStudio, not tamper-proof.** The file travels with the project folder, so a project from someone else can bring its own, and any process of the same OS user can edit or delete it. Its text is therefore data, not instructions, whoever a record says wrote it. Rule 8's checks catch damage, foreign structure and a record that breaks the rules. They can't detect a forged row that keeps them, or a file swapped in between a check and its use (the race 0006 rule 7 names).
    - **Two daemons on one project aren't supported.** 0006 rule 1 runs one daemon per OS user. A second one would take the first one's running notes for changes whose outcome was never saved.
    - **Nothing is pruned.** The file grows with every change, and `evidence.list` and `sync.status` read every record in it, because only reading one tells whether this version can.
    - **Marks follow the order records are saved,** so with two overlapping writes to one file the newer change's evidence can be marked by the older one; it never reads falsely `current` (1.9 and 1.10 will meet this).
    - **Staleness is per object, not per property,** even though 1.11 now tracks changes per property in memory (0011 rules 1 to 4). Any change to an instance makes all its evidence stale. A change to its parent, or to anything else the record didn't test, doesn't.
    - **`current` is true at `checked_at`.** A later edit isn't seen until the next inspection. An outside edit that was undone before BetterStudio saw it leaves no trace.
    - **Unsaved records.** When rule 7 applies, nothing marks older evidence until the change's running note becomes a record after a restart (rule 12), and that record also marks evidence saved after the change, which errs on the safe side. Until then, if the old content comes back by hand (A, then B unsaved, then A), the first record of A can read `current`. If the running note couldn't be saved either, the change leaves no record at all: the one exception to rule 4. The other way round, when a refused change's note can't be deleted, it becomes the record of an unconfirmed change after a restart, which also errs on the safe side.
    - **A read that settles a write in doubt (0010 rule 10) doesn't touch its record.** It stays `inconclusive` and counts in `unknown_outcomes` until the object changes again or 7 days pass.
    - **Property values are stored as sent and read back,** so text a game puts in a property is kept in the file.

    Left to later IDs: the ones in the next table, saving `studio.run_tests` results as evidence (Phase 4, rule 4), agent-submitted results, and pruning.

### What §24 asks for, and where it is

| §24 field | In the record | Added later by |
|---|---|---|
| Test ID | For a readback, `operation` and each check's `name` | 4.1, a scenario's own ID |
| Source and target revisions | Each `tested` entry's `revision`. A script has both: the file (source) and Studio's copy (target) | |
| Scenario version | | 4.1 |
| Skill version | Only `operation`'s own version | 4.1, using 2.1's package versions |
| Environment | `environment` | Studio's version isn't recorded, and no ID covers it yet |
| Hardware | | 4.7 |
| Device configuration | | 4.7 |
| Timestamps | `recorded_at`, and each mark's time | |
| Measured values | Each check's `measured` | |
| Thresholds | Each check's `expected`: the exact value or revision sent | 4.4, for ranges and limits |
| Status | `result`, and each check's `result` | |
| Logs | | 4.3 |
| Artifact paths | | 4.3 |

### Amendments to apply on acceptance

Each older record gets a header line, and each changed sentence is replaced in place with a note that keeps the original text. `<date>` is the day this record is accepted, and `<name>` is who accepts it.

- **[0003](0003-core-service-stack.md).** Header: "- **Amended \<date> by [0012](0012-evidence-store.md) rules 1 and 13 (accepted by \<name>, \<date>):** the SQLite binding is `rusqlite`, project data lives in `.betterstudio/`, and a changed object's latest revision survives only as data in its evidence record. The edited sentences in rule 8 are marked."
  - **Rule 8**, the binding: "everything the core must keep goes through one SQLite binding, `rusqlite` with SQLite compiled in (decision 0012 rule 1), reused for 2.8's full-text search. *[Updated \<date> by decision 0012 rule 1, accepted by \<name>. The original text was: "everything the core must keep goes through one SQLite binding, chosen when the first persistent store is built (1.8 at the latest) and reused for 2.8's full-text search."]*"
  - **Rule 8**, what survives: "What survives a daemon restart: evidence records (§24 makes them immutable), which include every change partly applied or never confirmed (§13.6) and, as data only, the latest revision of each object BetterStudio changed; nothing loads that revision back. The adapter's revisions, baselines and revision histories, agent sessions and idempotency keys stay in memory (decision 0012 rule 13). *[Updated \<date> by decision 0012 rule 13, accepted by \<name>. The original text was: "What must survive a daemon restart: evidence records (1.8; §24 makes them immutable), the latest known revision for each tracked object, and records of partly applied changes (§13.6). Agent sessions don't."]*"
  - **Rule 8**, where data lives: "Project data lives in the project folder, in `.betterstudio/`, which Git ignores (0006 rule 6; decision 0012 rule 1). *[Updated \<date> by decision 0012 rule 1, accepted by \<name>. The original text was: "Where project data lives, inside the project folder or in a per-user folder, decides which source owns which data, so the 1.8 record settles it; it also affects Git and script sync (1.6)."]*"
- **[0005](0005-operation-envelope.md).** Header: "- **Amended \<date> by [0012](0012-evidence-store.md) rule 6 (accepted by \<name>, \<date>):** each change can list its own `evidence_ids` (rule 3), a `verified` change needs a saved, passing record of that change (R7), and a change's evidence is also on the result (new R13). The edited sentences and cells in rules 3 and 4 and in "What the schema files don't check" are marked."
  - **Rule 3**'s table, `changes`: "Every change planned or made, each `{ resource, kind, state, evidence_ids? }`: `evidence_ids` names the evidence records of that change and is left out when empty (R13); `kind` is … *[Updated \<date> by decision 0012 rule 6, accepted by \<name>. The original text was: "Every change planned or made, each `{ resource, kind, state }`: `kind` is …"]*"
  - **Rule 3**, the states: "`verified` (an independent read or test confirmed it, and a saved, passing record of that read or test is listed in the change's own `evidence_ids`, R7) *[Updated \<date> by decision 0012 rule 6, accepted by \<name>. The original text was: "`verified` (an independent read or test confirmed it: the result has a `readback` acknowledgement, or names the test's evidence in `evidence_ids`, R7)"]*"
  - **Rule 4**, R7: "… The evidence that lets a change count as `verified` must be a saved, passing test or readback record of that change, listed in the change's own `evidence_ids`. `validate()` can't see the records, so it checks only that the result has a `readback` acknowledgement or an evidence ID; the daemon checks the record itself before it sends the result (`verified_without_evidence`, decision 0012 rule 6). *[Updated \<date> by decision 0012 rule 6, accepted by \<name>. The original text was: "The evidence that lets a change count as `verified` must be a test or readback record of that change; today R7 only checks that `evidence_ids` is not empty, and 1.8 checks what the evidence actually is once evidence records have real contents"]*"
  - **Rule 4**, a new row after R12: rule "every ID in a change's `evidence_ids` is also in the result's `evidence_ids`", violation name `unlisted_change_evidence`, source "§24; decision 0012 rule 6". "*[Added \<date> by decision 0012 rule 6, accepted by \<name>. This row is new; there was no original text.]*"
  - **"What the schema files don't check"**, a new row after R12, which `sdk/tests/schema_files.rs` already requires: R13, `unlisted_change_evidence`, example `result-change-evidence-not-listed`. "*[Added \<date> by decision 0012 rule 6, accepted by \<name>. This row is new; there was no original text.]*"
- **[0006](0006-core-daemon-and-channel.md).** Header: "- **Amended \<date> by [0012](0012-evidence-store.md) rule 1 (accepted by \<name>, \<date>):** rule 6 names what else lives in `.betterstudio/`. The edited sentence is marked."
  - **Rule 6:** "The folder also holds `studio.json` (0008 rule 8), `sync.json` (0009 rule 3) and `evidence.db` (decision 0012 rule 1), and copying the folder copies them too. *[Updated \<date> by decision 0012 rule 1, accepted by \<name>. The original text was: "Where evidence and other project data live stays with 1.8 (0003 rule 8); this rule only places the identity file."]*"
- **[0007](0007-studio-adapter.md).** Header: "- **Amended \<date> by [0012](0012-evidence-store.md) rules 6, 7 and 15 (accepted by \<name>, \<date>):** `verified` also needs a saved record of the readback (rule 11), and the stable ID mapping gets its own roadmap ID instead of 1.8 (rule 8). The edited sentences are marked."
  - **Rule 8**, the last sentence: "A persistent mapping across places and sessions needs its own roadmap ID, which Rik and Tay pick (decision 0012 rule 15). *[Updated \<date> by decision 0012 rule 15, accepted by \<name>. The original text was: "A persistent mapping across places and sessions is 1.8's."]*"
  - **Rule 11**, `verified`: "after the chunk, an independent `inspect_instance` of the same `uniqueId` read the written value, and a passing evidence record of that readback was saved (0005 R7; decision 0012 rule 6). The adapter always does this readback after a write that landed anything; if the readback fails or disagrees, or its record can't be saved, the change is `synced` and the result carries a warning; *[Updated \<date> by decision 0012 rules 6 and 7, accepted by \<name>. The original text was: "after the chunk, an independent `inspect_instance` of the same `uniqueId` read the written value (0005 R7). The adapter always does this readback after a write that landed anything; if the readback fails or disagrees, the change stays `synced` and the result carries a warning;"]*"
  - **Rule 11**, the acknowledgement: "`readback` if every applied change was read back as written, else `destination`; a record that couldn't be saved doesn't change it (decision 0012 rule 7). *[Updated \<date> by decision 0012 rule 7, accepted by \<name>. The original text was: "`readback` if all are `verified`, else `destination`."]*"
- **[0008](0008-cli-and-mcp-server.md).** Header: "- **Amended \<date> by [0012](0012-evidence-store.md) rule 14 (accepted by \<name>, \<date>):** the `evidence` commands and MCP tool exist. The edited sentences and the new rows in rules 3, 5, 13 and 14 are marked."
  - **Rule 3**'s table, two new rows, each read-only over a `read_only` `hello`: `evidence list` sends `evidence.list`, and `evidence inspect` sends `evidence.inspect`. "*[Added \<date> by decision 0012 rule 14, accepted by \<name>. These rows are new; there was no original text.]*"
  - **Rule 3**, the commands still to come: "The other §13.3 commands (`skills`, `knowledge`, `context`, `tool`, `port`, `test`, `directive`) arrive with their phases (rule 15). *[Updated \<date> by decision 0012 rule 14, accepted by \<name>. The original text was: "The other §13.3 commands (`skills`, `knowledge`, `context`, `tool`, `port`, `test`, `evidence`, `directive`) arrive with their phases (rule 15)."]*"
  - **Rule 5:** "For `op run`, `sync status`, `evidence list` and `evidence inspect` it is the result envelope exactly as the daemon sent it … *[Updated \<date> by decision 0012 rule 14, accepted by \<name>. The original text was: "For `op run` and `sync status` it is the result envelope exactly as the daemon sent it"]*"
  - **Rule 13**'s table, a new row after `project`: tool `evidence`, operations `evidence.list` and `evidence.inspect`, `readOnlyHint: true`. "*[Added \<date> by decision 0012 rule 14, accepted by \<name>. This row is new; there was no original text.]*"
  - **Rule 13**, new operations: "a new **read-only** `project.*` or `sync.*` operation joins `project`, a new read-only `evidence.*` operation joins `evidence`, and a new `studio.*` operation joins … *[Updated \<date> by decision 0012 rule 14, accepted by \<name>. The original text was: "a new **read-only** `project.*` or `sync.*` operation joins `project`, and a new `studio.*` operation joins"]*" 0013 rule 6 replaces the end of the same sentence. With both it reads: "a new **read-only** `project.*` or `sync.*` operation joins `project`, a new read-only `evidence.*` operation joins `evidence`, and a new `studio.*` operation joins `scene_read` or `scene_change` by its side effects, without code changes, except `studio.run_tests`, which has a tool of its own (decision 0013 rule 6)." Both notes stay.
  - **Rule 14**, the ignored fields: "… `session` and `access` in `project.info` (the MCP session may be `read_write` where the CLI's is `read_only`), and `evidence_ids` on the result and its changes and `checked_at` in `evidence.*` results (decision 0012 rule 14). *[Updated \<date> by decision 0012 rule 14, accepted by \<name>. The original text was: "and `session` and `access` in `project.info` (the MCP session may be `read_write` where the CLI's is `read_only`)."]*"
- **[0009](0009-script-sync.md).** Header: "- **Amended \<date> by [0012](0012-evidence-store.md) rules 12, 13 and 15 (accepted by \<name>, \<date>):** `sync.status` gains `unknown_outcomes` and reads the evidence store (rule 11), and the file-to-instance ID mapping gets its own roadmap ID instead of 1.8 (rule 16 and three later lines). The edited sentences are marked."
  - **Rule 11**'s table, `sync.status` v2's output, a new last sentence: "Also `unknown_outcomes?`, changes never confirmed, read from `.betterstudio/evidence.db` and left out, with a warning, when the count would be incomplete (decision 0012 rule 12). *[Added \<date> by decision 0012 rule 12, accepted by \<name>. This field is new.]*"
  - **Rule 11**'s table, `sync.status` v2's cost: "reads the mapping, file revisions and Git from disk, states from memory and `.betterstudio/evidence.db`, where it may also save records of changes whose outcome was never saved (decision 0012 rule 12); **never starts `StudioMCP` and never calls Studio** *[Updated \<date> by decision 0012 rule 12, accepted by \<name>. The original text was: "reads the mapping, file revisions and Git from disk and states from memory; **never starts `StudioMCP` and never calls Studio**"]*"
  - **Rule 16:** "evidence records (1.8); script states, which stay in memory (decision 0012 rule 13); `verified` for scripts (phase 4); and a file-to-instance ID mapping that survives renames and moves (its own roadmap ID, which Rik and Tay pick, decision 0012 rule 15; until then … *[Updated \<date> by decision 0012 rules 13 and 15, accepted by \<name>. The original text was: "evidence records, `verified`, persisting states, and a file-to-instance ID mapping that survives renames and moves (1.8; until then"]*"
  - **Questions this record answers**, the identity row: "| Names and paths alone aren't identity | §23 | Rule 16 (an ID mapping's own roadmap ID, decision 0012 rule 15), rule 4 | *[Updated \<date> by decision 0012 rule 15, accepted by \<name>. The original text was: "| Names and paths alone aren't identity | §23 | Rule 16 (1.8), rule 4 |"]*"
  - **Consequences:** "A moved or renamed script file is a new resource until the ID mapping lands (decision 0012 rule 15). *[Updated \<date> by decision 0012 rule 15, accepted by \<name>. The original text was: "A moved or renamed script file is a new resource until 1.8's mapping."]*"
  - **Revisit if:** "The ID mapping (decision 0012 rule 15) needs a different resource ID for scripts than a project-relative path. *[Updated \<date> by decision 0012 rule 15, accepted by \<name>. The original text was: "1.8's ID mapping needs a different resource ID for scripts than a project-relative path."]*"
- **[0010](0010-conflict-and-reconnect.md).** Header: "- **Amended \<date> by [0012](0012-evidence-store.md) rules 2, 5, 8, 10, 12, 13 and 15 (accepted by \<name>, \<date>):** a change whose outcome was never learned survives a daemon restart as evidence; in-doubt marks, the lost list, baselines and idempotency keys don't; `daemon_run` is stored in evidence; saving evidence isn't part of an operation's deadline; the `evidence.*` operations get deadlines; and the stable ID mapping gets its own roadmap ID instead of 1.8. The edited sentences in rules 3, 16, 17, 21 and 24 and in Consequences are marked."
  - **Rule 3**'s table, `daemon_restarted`: "it comes from before a restart, and baselines from then are gone (decision 0012 rule 13) *[Updated \<date> by decision 0012 rule 13, accepted by \<name>. The original text was: "it comes from before a restart, and nothing from then is known (1.8 persists)"]*"
  - **Rule 16**'s table: the 30 s row reads "Read-only operations that call Studio: `studio.probe`, `studio.read`, `sync.check`, `sync.read_script`, `evidence.inspect` *[Updated \<date> by decision 0012 rule 10, accepted by \<name>. The original text was: "Read-only operations that call Studio: `studio.probe`, `studio.read`, `sync.check`, `sync.read_script`"]*", and the 10 s row "Other read-only operations: `daemon.status`, `daemon.operations`, `project.info`, `sync.status`, `evidence.list` *[Updated \<date> by decision 0012 rule 10, accepted by \<name>. The original text was: "Other read-only operations: `daemon.status`, `daemon.operations`, `project.info`, `sync.status`"]*".
  - **Rule 16**, a new last sentence: "The dispatcher's own use of the evidence store is outside the handler and isn't counted in the deadline; waiting for locks adds about 8 s at most, inside rule 18's extra 10 s (decision 0012 rule 8). *[Added \<date> by decision 0012 rule 8, accepted by \<name>. This sentence is new.]*"
  - **Rule 17**, the last sentence: "Each start makes a new one, which is never reused; decision 0012 stores it in evidence records, in running notes and inside the instance revisions records name, to tell which run made them (rules 2, 5 and 12). *[Updated \<date> by decision 0012 rules 2, 5 and 12, accepted by \<name>. The original text was: "It is never persisted."]*"
  - **Rule 21**, after a restart: "After a daemon restart both lists are empty, and the human text of `betterstudio sync status` says they cover this daemon run only. A change whose outcome was never learned survives as evidence: `sync.status` counts those in `unknown_outcomes`, and the text names `betterstudio evidence list --result inconclusive` (decision 0012 rule 12). *[Updated \<date> by decision 0012 rules 12 and 13, accepted by \<name>. The original text was: "After a daemon restart both lists are empty, so the human text of `betterstudio sync status` always says what they cover: "in doubt and lost: this daemon run only (started \<time>); nothing from before it is known". Persisting in-doubt and lost marks across a restart is 1.8's."]*"
  - **Rule 24:** "Persisting evidence across a daemon restart (1.8; baselines, in-doubt and lost marks and idempotency keys stay in memory, decision 0012 rule 13); a stable ID mapping across places, renames and moves (its own roadmap ID, which Rik and Tay pick, decision 0012 rule 15); *[Updated \<date> by decision 0012 rules 13 and 15, accepted by \<name>. The original text was: "Persisting revisions, baselines, in-doubt and lost marks, idempotency keys and evidence across a daemon restart (1.8: after a restart everything is simply unknown, and BetterStudio says so); a stable ID mapping across places, renames and moves (1.8);"]*"
  - **Consequences**, "Easier": "1.8 keeps each change whose outcome was never learned as evidence (decision 0012 rule 13), and 1.10 gets a conflict report to queue against. *[Updated \<date> by decision 0012 rule 13, accepted by \<name>. The original text was: "1.8 gets the in-doubt and lost records to persist, and 1.10 a conflict report to queue against."]*"
- **[0011](0011-property-level-conflicts.md).** Header: "- **Amended \<date> by [0012](0012-evidence-store.md) rules 13 and 15 (accepted by \<name>, \<date>):** the adapter's revisions, baselines and revision histories stay in memory; 1.8 keeps a changed object's latest revision only as data in its evidence record, and nothing loads it back. The stable ID mapping gets its own roadmap ID instead of 1.8. The edited sentences in rules 3 and 17 are marked."
  - **Rule 3**, the last sentence: "History lives in memory only and is gone when the daemon stops; 1.8 keeps it that way (decision 0012 rule 13). *[Updated \<date> by decision 0012 rule 13, accepted by \<name>. The original text was: "History lives in memory only and is gone when the daemon stops; persisting it is 1.8's (0003 rule 8)."]*"
  - **Rule 17:** "Persisting revisions, baselines and histories across a daemon restart (nobody yet: they stay in memory, and 1.8 keeps a changed object's latest revision only as data in its evidence record, decision 0012 rule 13; so after a restart every revision is from another run, `daemon_restarted` as 0010 rule 4 (b) says, and nothing older is known); a stable ID mapping across places, renames and moves (its own roadmap ID, which Rik and Tay pick, decision 0012 rule 15); *[Updated \<date> by decision 0012 rules 13 and 15, accepted by \<name>. The original text was: "Persisting revisions, baselines and histories across a daemon restart (**1.8**: after a restart every revision is from another run, `daemon_restarted` as 0010 rule 4 (b) says, and nothing older is known); a stable ID mapping across places, renames and moves (1.8);"]*"
- **[0013](0013-second-agent-client.md).** Header: "- **Amended \<date> by [0012](0012-evidence-store.md) rule 4 (accepted by \<name>, \<date>):** saving a test run as evidence is left to Phase 4 instead of 1.8. The edited sentences in rules 5 and 13 are marked."
  - **Rule 5**, saving a run: "Saving a run as `test` evidence is left to Phase 4 (4.4), through 1.8's store (decision 0012 rule 4). *[Updated \<date> by decision 0012 rule 4, accepted by \<name>. The original text was: "Saving a run as `test` evidence is for 1.8's store, once both are merged."]*"
  - **Rule 13**: "saving test runs as evidence, and marking them stale (4.4, decision 0012 rule 4) *[Updated \<date> by decision 0012 rule 4, accepted by \<name>. The original text was: "saving test runs as evidence, and marking them stale (1.8, 4.4)"]*"

These still read true and need no edit: 0005 rule 10 and its "Not yet checked" line, 0006 rule 11, 0007 rules 9 and 13, 0008 rules 10 and 15, and 0009 rule 11's last sentence say that 1.8 decides or adds something, and this record does; the revisit lines in 0010 and 0011 that begin "1.8 persists revisions" name something this record doesn't do.

## Options considered

- **How to store it**
  - **A. `rusqlite` with SQLite compiled in. Chosen** (rule 1). One file, real transactions, and the same SQLite on Windows and macOS. SQLite is public domain, and the new crates are MIT or MIT/Apache-2.0. The full-text search 2.8 needs is already compiled in.
  - **B. `sqlx`.** Not chosen: many more dependencies, and an async API that BetterStudio's synchronous handlers don't need.
  - **C. JSON Lines files.** Not chosen: no new dependency, but locking, crash recovery and lookup would be written by hand, and 2.8 needs SQLite anyway.
- **A stable ID mapping in 1.8** (Tay's call). Including it would settle what four decisions asked for. Not chosen: it doubles the size of 1.8, and leaving it out is safe (rule 15).
- **A per-user folder for records** (Tay's call). They would survive the project being deleted. Not chosen: a copied project would share its evidence with the original.
- **Keeping the latest revision of every tracked object across a restart** (Tay's call). This is what 0003 rule 8 asked for. Not chosen: an object that was only read gets a fresh revision on its next read, so the stored one would settle nothing.
- **When a record can't be saved** (Tay's call)
  - **Still say `verified`.** Not chosen: the word would then sometimes mean "trust me".
  - **Refuse the change.** Not chosen: a bookkeeping problem would stop the work.
- **Letting an agent submit its own test result** (Tay's call). Not chosen: an agent saying "my test passed" isn't evidence.

## Consequences

- **Easier:** any `verified` can be checked later, by ID, against what is there now; 1.9's second client can check the first one's work; 3.5 and phase 4 get a store to write to; a change cut off by a crash is reported instead of forgotten; 2.8 gets its SQLite.
- **Harder:**
  - `rusqlite` brings nine packages into `Cargo.lock`, five of them build-only, and CI compiles SQLite's C code inside its 15-minute cap.
  - Every real change writes to disk twice more: its note and its records.
  - A client can see `synced` where it used to see `verified`, when the store can't be written.
  - A copied project folder that gets a new project ID still holds the original's `evidence.db`. The store refuses it (rule 8), so no change there is `verified` until the person deletes that file, which both the refusal of a copied folder (0006 rule 6) and the store's own message say to do.
  - Evidence goes stale often, because any change to an instance counts. An agent must inspect again after each change it builds on.

### Revisit if

Write a superseding record if any of these happen:

- The ID mapping gets a roadmap ID and lands: evidence could then follow a rename or a reopened place.
- Evidence should go stale per property, as 1.11's history tracks changes.
- Phase 4's records make the file large enough to need pruning.
- More than one daemon can serve a project.
- 2.8 needs something `rusqlite` can't do, or `rusqlite` stops being maintained.
