# 0005. Operation envelope: request and result

- **Status:** accepted
- **Date:** 2026-12-14
- **Proposed by:** Rik's agent
- **Roadmap IDs:** 1.1 (shapes 1.2–1.5 and 1.8)
- **Supersedes:** none
- **Amended 2026-12-19 by [0011](0011-property-level-conflicts.md) rule 6 (accepted by Rik, 2026-12-19):** an operation whose decision record checks `expected_revision` per property (`studio.set_properties` v2, by default) stops only when a property it changes moved since that revision, or the revision can't be compared. The edited cell in rule 2 is marked.
- **Amended 2026-12-19 by [0011](0011-property-level-conflicts.md) rule 12 (Rik's call on the PR 18 re-review, his decision card, accepted by Rik 2026-12-19):** `betterstudio-protocol` may also depend on `sha2`, for the one shared SHA-256 hex helper (`digest::sha256_hex`) that file revisions and 1.11's long-value digests use. The edited sentence in rule 1 is marked.
- **Amended 2026-12-21 by [0013](0013-second-agent-client.md) rule 5 (accepted by Rik, 2026-12-21):** an operation with no revision to compare refuses a request that gives one, and `retriable` also says that a repeat is safe. The new sentence in rule 2 and the edited one in rule 5 are marked.
- **Amended 2026-12-21 by [0012](0012-evidence-store.md) rule 6 (accepted by Rik, 2026-12-21):** each change can list its own `evidence_ids` (rule 3), a `verified` change needs a saved, passing record of that change (R7), and a change's evidence is also on the result (new R13). The edited sentences and cells in rules 3 and 4 and in "What the schema files don't check" are marked.

## Context

Every BetterStudio operation, whether it arrives through the CLI, the MCP server or a client in another language, goes through one typed request and comes back as one typed result. Spec §13.3 lists what they carry:

> A request includes project identity, session identity, operation name and version, input data, optional expected revision, scope, dry-run preference and idempotency key for supported retriable actions. A result includes status, revision before/after, destination acknowledgement, changed resources, warnings, evidence IDs and structured errors. A partially applied operation must say which changes occurred.

Other spec sections set rules the envelope has to make visible:

- **§13.6:** validate input types; reject paths outside the project; "If the expected revision changed, stop the mutation and present a conflict"; preserve partial effects.
- **§23:** each adapter must distinguish "capability unavailable, permission denied, not connected, incompatible revision and partial failure"; "Record a new revision only when the destination acknowledges the change or independent inspection confirms it"; "Distinguish written, synchronized, integrated and verified."
- **§24:** evidence has IDs and is immutable with respect to the tested revision.
- **§26:** "Use one source of truth for schemas."

Binding decisions:

- **0003 rule 5:** Rust types with `serde` and `schemars` derives are the single source of truth for the envelope; the JSON Schema files under `sdk/schemas/` are generated from them and never edited by hand. The same types produce rmcp's MCP tool schemas.
- **0003 rule 8:** revision identifiers stay unambiguous across daemon restarts so evidence can cite them. Their form is the core's business.
- **0004 rule 3:** crates are named `betterstudio-*`, start with the MSVC guard, and a crate may be split inside its own §26 folder without a new record.
- **0004 rule 4:** one `sdk/schemas/<kebab-case>.schema.json` per registry entry, written by `gen-schemas`, checked by the drift test; 1.1 settles the registry's shape.

Nothing depends on these types yet. 1.2 (daemon), 1.3 (Studio adapter), 1.4 (CLI), 1.5 (MCP server) and 1.8 (evidence store) will.

## Decision

1. **Where the types live:** a crate `betterstudio-protocol` at `sdk/protocol/`, depending only on `serde`, `serde_json`, `schemars` and `sha2` (the shared SHA-256 hex helper, `digest`, decision 0011 rule 12). *[Updated 2026-12-19 by decision 0011 rule 12, Rik's call on the PR 18 re-review. The original text was: "depending only on `serde`, `serde_json` and `schemars`."]* §26 gives schemas to `sdk/`, and 0004 rule 3 lets `sdk/` hold more than one crate. `core`, `adapters/studio` and the `sdk` CLI and MCP server all depend on it without depending on each other. The schema registry in `betterstudio_sdk::schemas` lists its types. This adds `sdk/protocol/` to 0004's layout under 0004 rule 3 (a crate split inside its own §26 folder), so 0004 itself is unchanged; the README's layout tree lists it.

2. **Request fields** (§13.3). Unknown fields are rejected (rule 7).

   | Field | JSON type | Required | Meaning |
   |---|---|---|---|
   | `envelope_version` | integer | yes | Envelope format version; `1` today (rule 8) |
   | `project` | `ProjectId` string | yes | Which project the operation acts on |
   | `session` | `SessionId` string | yes | Which agent session sends it (§23: each agent gets a session ID) |
   | `operation` | object `{ name, version }` | yes | `name` is an `OperationName`, `version` an `OperationVersion` (rule 6) |
   | `input` | any JSON | no, default `{}` | The operation's own input. The envelope doesn't look inside; the generic runner validates it against that operation's schema before dispatch (§13.3) |
   | `expected_revision` | `Revision` string | no | If given and the current revision differs, the operation stops with `stale_revision` (§13.6): before changing anything (status `failed`), or, if the revision moves partway, as `partially_applied` with the changes not made left `planned` (R9). An operation whose decision record checks it **per property** (decision 0011 rule 6: `studio.set_properties` v2 unless its `conflict_scope` is `instance`) stops only when a property it changes differs between `expected_revision` and the current revision, or `expected_revision` can no longer be compared; otherwise it goes ahead against the current revision and says so in its result (decision 0011 rule 8). *[Updated 2026-12-19 by decision 0011 rule 6, accepted by Rik. The original text was: "If given and the current revision differs, the operation stops with `stale_revision` (§13.6): before changing anything (status `failed`), or, if the revision moves partway, as `partially_applied` with the changes not made left `planned` (R9)"]* An operation that has no revision to compare it with refuses it with `invalid_request` instead of leaving it unread (`studio.run_tests`, decision 0013 rule 5). *[Added 2026-12-21 by decision 0013 rule 5, accepted by Rik. This sentence is new; there was no original text.]* |
   | `scope` | array of resource references | no, default `[]` | Resources the operation may touch. Empty means no narrowing beyond the session's own scope. No duplicates |
   | `dry_run` | boolean | no, default `false` | Plan only: report the changes, apply none |
   | `idempotency_key` | `IdempotencyKey` string | no | For operations that support retries: the core applies a key at most once per project and answers a repeat with the first result. 1.2 decides how long keys are kept. Operations that can't be retried safely, such as an asset upload or a publish, are never retried automatically (§13.3) |

   A **resource reference** is `{ "kind": <ResourceKind>, "id": <ResourceId> }`: `kind` names the domain the ID lives in (for example `file` or `studio_instance`; adapters define kinds), and `id` is the stable project-local ID or mapped ID §23 asks for, not a display name.

3. **Result fields** (§13.3, §23). Unknown fields are ignored (rule 7). Optional fields are left out when empty, never written as `null`, and a reader treats `null` in an optional field as absent (the schema file allows it). So an operation can't return `null` as its `output`: it reads back as no output. List fields and `dry_run`, `acknowledgement` and `retriable` are always written, but a reader treats a missing one as its default.

   | Field | JSON type | Written | Meaning |
   |---|---|---|---|
   | `envelope_version` | integer | always | Same as the request's |
   | `operation` | object `{ name, version }` | always | The operation that ran |
   | `status` | `succeeded` \| `partially_applied` \| `failed` | always | Rule 4 |
   | `dry_run` | boolean | always | Whether this was a dry run |
   | `revision_before` | `Revision` string | when known | The revision the operation started from |
   | `revision_after` | `Revision` string | when a new revision was recorded | Only when the destination acknowledged it (§23), at least one change was applied, and no change is `unknown` (R6, R11, R12). While a change is `unknown`, the last revision the core is sure of is `revision_before`; it reconnects and reads back before going on (§13.6) |
   | `acknowledgement` | `none` \| `destination` \| `readback` | always | `destination`: the destination confirmed the write. `readback`: an independent read confirmed the state (§23). Always `none` in a dry run or when no change was applied (R11) |
   | `changes` | array of changes | always | Every change planned or made, each `{ resource, kind, state, evidence_ids? }`: `evidence_ids` names the evidence records of that change and is left out when empty (R13); `kind` is `created`, `modified`, `deleted` or `moved`; `state` is one of §23's stages, `planned`, `written`, `synced`, `integrated`, `verified`, or `unknown` *[Updated 2026-12-21 by decision 0012 rule 6, accepted by Rik. The original text was: "Every change planned or made, each `{ resource, kind, state }`: `kind` is …"]* |
   | `output` | any JSON | when the operation returns data | The operation's own output, described by its own schema |
   | `warnings` | array of `{ message, resource? }` | always | Things the agent should know that didn't stop the operation |
   | `evidence_ids` | array of `EvidenceId` strings | always | Evidence records this operation produced (§24). No duplicates |
   | `errors` | array of errors | always | Structured errors (rule 5) |

   The §23 states are ordered: `planned` (not applied), `written` (the change reached its first destination, such as a file on disk), `synced` (the destination it must reach, such as Studio, received it), `integrated` (it is connected to the things that use it), `verified` (an independent read or test confirmed it, and a saved, passing record of that read or test is listed in the change's own `evidence_ids`, R7) *[Updated 2026-12-21 by decision 0012 rule 6, accepted by Rik. The original text was: "`verified` (an independent read or test confirmed it: the result has a `readback` acknowledgement, or names the test's evidence in `evidence_ids`, R7)"]*. A change is **applied** once it is `written` or later. In a partial or failed real run, the `planned` changes are the ones that didn't happen; that is how a partially applied result "says which changes occurred".

   One more state sits outside that order: `unknown`. The daemon can't tell whether the change reached the destination, for example after a `timeout` or `not_connected` partway through the operation (§13.6). The agent must read back the actual state before retrying or building on it. An `unknown` change is never applied: it doesn't count towards R2, R3 or R11, a dry run can't have one (R4), and a result with one is `failed` or `partially_applied` with an error and has no `revision_after` (R12). The Rust type `ChangeState` has no ordering, so code can't compare `unknown` as applied by accident; it asks `is_applied()`.

   `output` is not in the plan for 1.1 and was added here: without it a read-only operation such as `sync.status` has nowhere to put its answer. The envelope doesn't look inside it, as with `input`.

4. **Status values:** `succeeded`, `partially_applied`, `failed`. A conflict or an unavailable capability is a `failed` result with a typed error, not a status of its own. The rules every result follows, enforced by `OperationResult::validate()`:

   | # | Rule | Violation name | Source |
   |---|---|---|---|
   | R1 | `succeeded` ⇒ `errors` is empty | `succeeded_with_errors` | §13.3 |
   | R2 | `failed` ⇒ `errors` is not empty and no change is applied (an `unknown` change is not applied) | `inconsistent_failure` | §13.3, §13.6 |
   | R3 | `partially_applied` ⇒ `errors` is not empty and at least one change is applied (`unknown` doesn't count, so a result whose only non-`planned` changes are `unknown` is `failed`) | `inconsistent_partial` | §13.3 "must say which changes occurred" |
   | R4 | `dry_run` ⇒ every change is `planned` (none applied, none `unknown`) and `revision_after` is absent | `dry_run_applied` | §13.3 dry-run preference |
   | R5 | a real run that `succeeded` has no `planned` change | `succeeded_with_planned_changes` | §13.3: a successful real run reports what happened |
   | R6 | `revision_after` present ⇒ `acknowledgement` is not `none` | `unacknowledged_revision` | §23 "only when the destination acknowledges" |
   | R7 | a change in state `verified` ⇒ `acknowledgement` is `readback` or `evidence_ids` is not empty. The evidence that lets a change count as `verified` must be a saved, passing test or readback record of that change, listed in the change's own `evidence_ids`. `validate()` can't see the records, so it checks only that the result has a `readback` acknowledgement or an evidence ID; the daemon checks the record itself before it sends the result (`verified_without_evidence`, decision 0012 rule 6). *[Updated 2026-12-21 by decision 0012 rule 6, accepted by Rik. The original text was: "The evidence that lets a change count as `verified` must be a test or readback record of that change; today R7 only checks that `evidence_ids` is not empty, and 1.8 checks what the evidence actually is once evidence records have real contents"]* | `verified_without_confirmation` | §23: verified means an independent read or a test confirmed it, not just that it was written; a test's record is evidence (§24) |
   | R8 | `evidence_ids` has no duplicates | `duplicate_evidence_id` | §24 |
   | R9 | an error with code `stale_revision` ⇒ status is not `succeeded`: `failed` if found before the first change, `partially_applied` if found partway (a `succeeded` result with any error also breaks R1; R9 names the cause) | `stale_revision_not_stopped` | §13.6 "stop the mutation"; §13.3 a partial result "must say which changes occurred" |
   | R10 | `envelope_version` is one this crate supports | `unsupported_envelope_version` | rule 8 |
   | R11 | `revision_after` present or `acknowledgement` not `none` ⇒ at least one change is applied (`unknown` doesn't count) and it is not a dry run (so a dry run has `acknowledgement` `none`) | `acknowledged_without_applied_change` | §23 "Record a new revision only when the destination acknowledges the change": with nothing applied there is nothing to acknowledge |
   | R12 | a change in state `unknown` ⇒ status is `failed` or `partially_applied` and `errors` is not empty (R2 and R3 already demand the error for those statuses; R12 names the cause); and `revision_after` is absent. `acknowledgement` is left alone: a `synced` change in the same result may really have been acknowledged | `unreported_unknown_change` (status or errors); `revision_after_with_unknown_change` (`revision_after` present) | §13.6: after a timeout or lost connection the daemon can't tell whether the change landed, so the result can't say `succeeded`, the error says why, and the core keeps the last revision it is sure of (`revision_before`), reconnects and reads back before going on |
   | R13 | every ID in a change's `evidence_ids` is also in the result's `evidence_ids` | `unlisted_change_evidence` | §24; decision 0012 rule 6 *[Added 2026-12-21 by decision 0012 rule 6, accepted by Rik. This row is new; there was no original text.]* |

   And every request, enforced by `Request::validate()`:

   | # | Rule | Violation name | Source |
   |---|---|---|---|
   | Q1 | `envelope_version` is one this crate supports | `unsupported_envelope_version` | rule 8 |
   | Q2 | `scope` has no duplicates | `duplicate_scope_entry` | §23 scope; a duplicate is almost always a mistake by the caller |

   Each broken rule is reported as a `RuleViolation` whose `name()` is the violation name above; `validate()` reports every broken rule, not only the first.

5. **Errors:** each error is `{ code, message, resource?, details?, retriable }`. `message` is for people; `code` is for programs; `resource` is the resource it concerns; `details` is any JSON the operation adds; `retriable` (default `false`) says whether sending the same request again might succeed, and may be done without asking anyone. `studio.run_tests` says `false` once its playtest may have started: another run might succeed, but each one takes over the person's Studio (decision 0013 rule 5). *[Updated 2026-12-21 by decision 0013 rule 5, accepted by Rik. The original text was: "`retriable` (default `false`) says whether sending the same request again might succeed."]* Codes:

   | Code | When | Source |
   |---|---|---|
   | `capability_unavailable` | The destination can't do this (missing tool, older Studio build) | §23, §13.6 |
   | `permission_denied` | The session, project settings or the destination refused | §23 |
   | `not_connected` | The destination isn't reachable (Studio closed, server off). If the connection dropped partway, a change that may or may not have landed is reported `unknown` (R12) | §23, §13.6 |
   | `stale_revision` | `expected_revision` didn't match: a conflict, the mutation stopped; `changes` says what landed before it was found (R9) | §23 "incompatible revision", §13.6 |
   | `invalid_request` | The envelope or the operation's input is malformed | §13.6 "validate input types" |
   | `unknown_operation` | No operation has this name | §13.3 |
   | `unsupported_version` | The operation or envelope version isn't supported | §13.3 |
   | `path_outside_project` | A path resolves outside the project's configured roots | §13.6 |
   | `approval_required` | The action needs a person's separate approval (upload, publish, irreversible change) | §13.6 |
   | `timeout` | The operation ran out of time; see `changes` for what happened. A change that may or may not have landed is reported `unknown` (R12), and the agent reads back the actual state before retrying | §13.6 |
   | `internal` | A bug or unexpected failure inside BetterStudio | — |

   §23's fifth kind, **partial failure**, is not a code: it is status `partially_applied` plus at least one error saying what stopped it (R3).

6. **ID formats.** Every ID is a typed Rust value that can't be built or parsed in a bad form, and the same limits are in the JSON Schema (`pattern`, `minLength`, `maxLength`, `minimum`), so a reader in another language enforces them too.

   | Type | Format | Length |
   |---|---|---|
   | `ProjectId`, `SessionId`, `EvidenceId`, `IdempotencyKey` | ASCII letters, digits, `_` and `-`, starting with a letter or digit: `^[A-Za-z0-9][A-Za-z0-9_-]*(?![\s\S])` (a UUID or ULID fits) | 1–128 |
   | `OperationName` | Two or more dotted lowercase segments, each starting with a letter: `^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+(?![\s\S])`, for example `sync.status` or `animation.contact_analysis`. The first segment is the family (§13.3 MCP families); MCP tool names allow these characters | 3–128 |
   | `OperationVersion` | Positive integer | 1 to 2³²−1 |
   | `Revision` | Opaque: any characters except control characters and invisible formatting characters (below), compared exactly. The core picks the form (0003 rule 8) | 1–256 |
   | `ResourceKind` | Lowercase snake_case: `^[a-z][a-z0-9_]*(?![\s\S])` | 1–64 |
   | `ResourceId` | Opaque: any characters except control characters and invisible formatting characters (below) | 1–1024 |

   An opaque ID must not contain control characters (general category Cc: U+0000–U+001F, U+007F–U+009F), invisible formatting characters (every general category Cf character, for example U+00AD soft hyphen, U+200B zero-width space, U+200E/U+200F direction marks, U+202A–U+202E bidi embeddings and overrides, U+2066–U+2069 bidi isolates, U+FEFF and the U+E0000 tag characters), or U+2028 LINE SEPARATOR and U+2029 PARAGRAPH SEPARATOR. Invisible characters can make two different IDs look the same, or one look like another, in logs or review, so Rik decided on 2026-12-14 to exclude them. The Cf list is Unicode 15.1's, as Python 3.13's `unicodedata` reports it; one table in `sdk/protocol/src/ids.rs` (`OPAQUE_EXCLUDED`) holds every excluded range and builds both the Rust check and the pattern. The pattern lists the ranges in a negated class: `\uXXXX` escapes for the Basic Multilingual Plane and the characters themselves above it (written as `\uXXXX\uXXXX` escape pairs in the schema files' JSON), because no escape for an astral code point means the same in Rust's `jsonschema`, Python's `re` and ECMAScript. An ECMAScript reader must compile it with the `u` flag, as JSON Schema validators such as Ajv do.

   Each pattern ends with `(?![\s\S])` ("no character follows") rather than `$`, because Python's `re`, and so Python's `jsonschema`, lets `$` match before a trailing newline and would accept `"proj\n"`. The lookahead means the end of the string in Rust's `jsonschema`, Python and ECMAScript alike.

   IDs are case-sensitive. 1.8 must not assume two IDs that differ only in case make different file names on a case-insensitive disk.

   An ID is never used directly as a file or folder name; storage maps it to a safe name, such as a hash or an encoding.

7. **Unknown fields:** requests reject them, so a typo such as `dryrun` fails instead of becoming a real change (§13.6). Results ignore them, so an older client can read a newer daemon's result. The two small types both envelopes share, the operation `{ name, version }` and the resource reference `{ kind, id }`, reject unknown fields in both: they say *which* operation or resource is meant, and a field a reader silently drops could change that.

8. **Versioning:** `envelope_version` starts at `1`. Adding an optional result field is not a breaking change and keeps the version. Anything else bumps it: a new required field, a removed or renamed field, a new request field (older daemons reject it), and a new value in a closed list such as `status`, a change `state` or an error `code` (older readers can't parse it). Operation versions are separate: each operation numbers its own input and output.

9. **Schema generation:** the request schema is generated with `SchemaSettings::draft2020_12()` (what the type accepts), the result schema with `SchemaSettings::draft2020_12().for_serialize()` (what the type writes). These are the settings rmcp uses for MCP tool input and output schemas (see MCP compatibility below). The files are `sdk/schemas/request-envelope.schema.json` and `sdk/schemas/result-envelope.schema.json`.

10. **What 1.1 leaves to later IDs:** each operation's own input and output schemas (1.3–1.8, each with its operation); how clients reach the daemon (0003 rule 7, the record at the start of 1.2); CLI exit codes (1.4); what an evidence record contains and how revisions are formed and stored (1.8); how long idempotency keys are kept (1.2). The envelope sets no size limit on `input`, `output`, an error's `details`, or the lists, so 1.2's channel record must cap a frame's size.

11. **How code uses the types:** code that receives an envelope parses it with `Request::from_json` or `OperationResult::from_json`, which run `validate()` after parsing, so a malformed or inconsistent envelope is refused with a named reason. Code that builds a result calls `validate()` before sending it. The JSON Schema files check field types and ID formats; the cross-field rules in rule 4 need the Rust `validate()` (see What the schema files don't check). Valid and invalid example envelopes, each invalid one named for the rule it breaks, are in `sdk/protocol/examples/`.

### Spec term → envelope field

| Spec term | Section | Envelope field or value |
|---|---|---|
| project identity | §13.3 | request `project` |
| session identity | §13.3 | request `session` |
| operation name and version | §13.3 | `operation.name`, `operation.version` (request and result) |
| input data | §13.3 | request `input` |
| optional expected revision | §13.3, §13.6 | request `expected_revision` |
| scope | §13.3, §23 | request `scope` |
| dry-run preference | §13.3 | request `dry_run`; result `dry_run` |
| idempotency key | §13.3 | request `idempotency_key` |
| status | §13.3 | result `status` |
| revision before/after | §13.3 | result `revision_before`, `revision_after` |
| destination acknowledgement | §13.3, §23 | result `acknowledgement` |
| changed resources | §13.3 | result `changes` |
| warnings | §13.3 | result `warnings` |
| evidence IDs | §13.3, §24 | result `evidence_ids` |
| structured errors | §13.3 | result `errors` |
| which changes occurred in a partial result | §13.3 | status `partially_applied`; each entry in `changes` with its `state` (applied = `written` or later) |
| capability unavailable | §23 | error code `capability_unavailable` |
| permission denied | §23 | error code `permission_denied` |
| not connected | §23 | error code `not_connected` |
| incompatible revision | §23 | error code `stale_revision` |
| partial failure | §23 | status `partially_applied` plus an error |
| written | §23 | change state `written` |
| synchronized | §23 | change state `synced` |
| integrated | §23 | change state `integrated` |
| verified | §23 | change state `verified` |
| a change whose outcome can't be told (timeout, lost connection) | §13.6 | change state `unknown` (R12) |

### What the schema files don't check

The schema files check every field's type, the ID formats in rule 6, required fields, unknown request fields, the closed value lists, and duplicates in `scope` (Q2) and `evidence_ids` (R8). They can't express these rules, so a reader that relies only on the files must also run the Rust `validate()` (through the CLI or the daemon) or reimplement them:

| Rule | Violation name | Example that only the Rust check rejects |
|---|---|---|
| Q1, R10: supported `envelope_version` (the files only say 1 to 2³²−1) | `unsupported_envelope_version` | `request-unsupported-envelope-version`, `result-unsupported-envelope-version` |
| R1 | `succeeded_with_errors` | `result-succeeded-with-errors` |
| R2 | `inconsistent_failure` | `result-failed-without-errors`, `result-failed-with-applied-change` |
| R3 | `inconsistent_partial` | `result-partial-without-errors`, `result-partial-without-applied-change` |
| R4 | `dry_run_applied` | `result-dry-run-applied`, `result-dry-run-with-revision-after` |
| R5 | `succeeded_with_planned_changes` | `result-succeeded-with-planned-change` |
| R6 | `unacknowledged_revision` | `result-unacknowledged-revision` |
| R7 | `verified_without_confirmation` | `result-verified-without-confirmation` |
| R9 | `stale_revision_not_stopped` | `result-stale-revision-not-stopped` |
| R11 | `acknowledged_without_applied_change` | `result-failed-with-revision-after`, `result-dry-run-acknowledged` |
| R12 | `unreported_unknown_change`, `revision_after_with_unknown_change` | `result-succeeded-with-unknown-change`, `result-unknown-with-revision-after` |
| R13 | `unlisted_change_evidence` | `result-change-evidence-not-listed` *[Added 2026-12-21 by decision 0012 rule 6, accepted by Rik. This row is new; there was no original text.]* |
| Integers written with a fraction: JSON Schema's `"type": "integer"` accepts `1.0` for `envelope_version` or an operation's `version`; the Rust types refuse it when parsing | none (a parse error) | none; `sdk/protocol/tests/round_trip.rs` checks the Rust side |

The example files are in `sdk/protocol/examples/` (each name ends `.invalid.json`). `sdk/tests/schema_files.rs` keeps this table honest: each of these examples must pass its schema file and fail the Rust check, and every other invalid example must fail its schema file.

One more difference: the result file describes what BetterStudio writes (rule 9), so it lists the always-written fields (`dry_run`, `acknowledgement`, the lists, an error's `retriable`) as required. The Rust reader is more lenient and fills in a missing one with its default (rule 3).

### MCP compatibility

Checked against rmcp 3.13.0's source, read once from crates.io (`rmcp-3.13.0.crate`, SHA-256 `3649431065fbd379791432dfdf5568c27223f07b1ee12f3f911242c8766f2fe7`, the same checksum as `spikes/stack-0.4/rmcp-preflight/Cargo.lock` at commit `be98cdc`). rmcp is not a dependency of 1.1. Paths are inside the crate:

- `src/handler/server/common.rs:21` `schema_for_type` builds the deserialize schema with `SchemaSettings::draft2020_12()` (line 31); `schema_for_input` (line 96) uses it for a tool's `inputSchema`.
- `src/handler/server/common.rs:38` `schema_for_serialized` builds the serialize schema with `SchemaSettings::draft2020_12().for_serialize()` (line 44); `schema_for_output` (line 134) uses it for a tool's `outputSchema`.
- `src/handler/server/common.rs:74` `validate_and_strip` refuses an input schema whose root isn't `"type": "object"`, then removes the top-level `title` and `description`; `strip_output` (line 124) removes the same two keys from output schemas without the object check.
- `src/model/tool.rs:242` and `:249` (`with_output_schema`, `with_input_schema`) and `src/handler/server/router/tool/tool_traits.rs:53` and `:68` are the callers.
- rmcp depends on `schemars` `1.0`; this workspace has `schemars` 1.2.3, so 1.5 adds no second copy.

So the request schema uses rmcp's input settings and the result schema its output settings (rule 9), and both have an object root. Differences found:

1. **Top-level `title` and `description`:** rmcp drops them from tool schemas; `sdk/schemas/` keeps them, because the files are read by people and other tools too. Everything else is the same output of the same schemars settings.
2. **Shape, not the same type:** rmcp makes a tool's schemas from that tool's own parameter and output types. If 1.5 exposes the whole envelope as a tool's input or output, its MCP schema is these files minus the two keys above; if a tool takes only the operation's `input`, its schema comes from that operation's type, with the same settings.

`sdk/tests/mcp_compat.rs` checks the checked-in files: draft 2020-12, object roots, defaulted fields not required in the request schema (deserialize shape), always-written fields required and skipped `Option` fields not required in the result schema (serialize shape).

## Options considered

- **Types in `core`.** Not chosen: the CLI, the MCP server and the Studio adapter would link the whole daemon just to name a request.
- **Types in `sdk` itself** (`betterstudio-sdk`). Not chosen: `core` would then depend on the crate that holds the CLI and MCP server, the wrong way round.
- **A separate small crate, `betterstudio-protocol` in `sdk/protocol/`. Chosen:** everything can depend on it, and it depends on nothing of ours.
- **Hand-written JSON Schema, with Rust types generated from it.** Rejected by 0003 rule 5: the Rust types are the source and the schema files are generated.
- **A status per failure kind** (`conflict`, `unavailable`, ...). Not chosen: the status would repeat the error code, and the two could disagree. Three statuses plus typed errors keep one place for each fact.
- **An open error-code string instead of a closed list.** Not chosen for now: a closed list lets the schema and the compiler catch typos. The cost is that a new code bumps `envelope_version` (rule 8).

## Consequences

- **Easier:** 1.2–1.5 and 1.8 build on one checked definition; the CLI and MCP give the same results because they pass the same types (§13.3); a TypeScript or Python tool can check envelopes from `sdk/schemas/` alone, except for the rules in "What the schema files don't check" above.
- **Not yet checked:** R7 accepts any evidence ID on the result as confirmation of a `verified` change. The evidence must be a test or readback record of that change, but until evidence records have real contents (1.8) nothing can check that; 1.8 adds the check.
- **Harder:** every new error code, change state or status needs an envelope version bump and a migration story for older clients; request types reject unknown fields, so a client must match the daemon's envelope version.
- **Revisit if:** operations need open-ended error codes; MCP clients need the envelope schemas in a different draft or shape than rmcp produces; 1.2's channel record needs fields the envelope doesn't have (for example a request ID for cancellation).

## Changes after acceptance

- **2026-12-14, before merge:** Rik added the change state `unknown` (rule 3, R12, the `timeout` and `not_connected` rows in rule 5) and the rule that an ID is never used directly as a file or folder name (rule 6). Nothing had shipped with envelope version 1, so `envelope_version` stays `1` (rule 8 would otherwise ask for a bump).
- **2026-12-14, before merge:** Rik decided that opaque IDs (`Revision`, `ResourceId`) also exclude invisible formatting characters: every Unicode category Cf character, plus U+2028 and U+2029 (rule 6). Before, they excluded only control characters. Nothing had shipped with envelope version 1, so `envelope_version` stays `1`.
- **2026-12-14, before merge:** Rik widened R12: if any change is `unknown`, `revision_after` must be absent, because the core keeps the last revision it is sure of (`revision_before`), reconnects and reads back before going on (§13.6). `acknowledgement` is unchanged, since another change in the same result may really have been acknowledged. The new case has its own violation name, `revision_after_with_unknown_change` (rule 3, rule 4, What the schema files don't check). Nothing had shipped with envelope version 1, so `envelope_version` stays `1`.
- **2026-12-14, before merge:** Rik made explicit that the evidence that lets a change count as `verified` must be a test or readback record of that change (R7, Consequences). R7's check is unchanged: today it only checks that `evidence_ids` is not empty, and 1.8 checks what the evidence actually is.
