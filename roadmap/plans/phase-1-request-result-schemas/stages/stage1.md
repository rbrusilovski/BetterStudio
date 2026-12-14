# Stage 1 · The envelope design, written down

- **End-user goal:** Rik and Tay can read one page, proposed decision 0005, that says what the request and result envelope contains, which crate owns it and how it changes over time, and accept or reject it.
- **Validation:** every field §13.3 names for requests and results, and every failure kind §23 names, maps to exactly one row of 0005's field tables (Phase 1.2's check prints the mapping).
- **Testing layer:** AUTONOMOUS. The worker writes and checks the record; acceptance is a person's call in Phase 5.5, not a test here.
- **Depends on:** nothing.

---

## Phase 1.1 · Draft decision 0005

**Goal:** `docs/decisions/0005-operation-envelope.md` exists with status `proposed` and states the design the later stages build.

**Deliverables:**
- `docs/decisions/0005-operation-envelope.md`, from `docs/decisions/0000-template.md`

The record must decide, each in a numbered rule an agent can follow:

1. **Where the types live:** crate `betterstudio-protocol` at `sdk/protocol/`, depending only on `serde`, `serde_json`, `schemars`. Why not `core` (the CLI and adapters would link the daemon) or `sdk` itself (core would depend on the CLI).
2. **Request fields** (§13.3): `envelope_version`, `project`, `session`, `operation` (`name` + `version`), `input` (any JSON, validated later against the operation's own schema), `expected_revision` (optional), `scope` (optional list of resource references), `dry_run` (default false), `idempotency_key` (optional).
3. **Result fields** (§13.3, §23): `envelope_version`, `operation`, `status`, `dry_run`, `revision_before`, `revision_after`, `acknowledgement` (none / destination / readback), `changes` (each with a resource reference, a change kind and a §23 state: planned / written / synced / integrated / verified), `warnings`, `evidence_ids`, `errors`.
4. **Status values:** `succeeded`, `partially_applied`, `failed`. A conflict or an unavailable capability is a `failed` result with a typed error, not a status of its own.
5. **Error codes:** at least the five §23 kinds (`capability_unavailable`, `permission_denied`, `not_connected`, `stale_revision`, and partial failure expressed as `partially_applied` plus an error), and the ones §13.3 and §13.6 imply: `invalid_request`, `unknown_operation`, `unsupported_version`, `path_outside_project`, `approval_required`, `timeout`, `internal`. Each error has `code`, `message`, optional `resource`, optional `details` (JSON), and `retriable`.
6. **ID formats:** project, session, evidence and idempotency IDs and operation names: which characters, length limits; operation names are dotted lowercase segments like `sync.status` or `animation.contact_analysis`; operation versions are positive integers. Revisions are opaque non-empty strings compared exactly (0003 rule 8 leaves their form to the core).
7. **Unknown fields:** requests reject unknown fields (a typo in `dry_run` must not turn into a real change, §13.6); results ignore them, so an older client can read a newer daemon's result.
8. **Versioning:** `envelope_version` starts at 1. Adding an optional result field is not a breaking change; anything else bumps the version. Operation versions are separate and belong to each operation.
9. **Schema generation:** requests use `SchemaSettings::draft2020_12()` (deserialize shape), results add `.for_serialize()`; files `request-envelope.schema.json` and `result-envelope.schema.json`.
10. **What 1.1 leaves to later IDs:** per-operation input and output schemas, the daemon channel (0003 rule 7, at the start of 1.2), CLI exit codes (1.4), evidence record contents (1.8).

**Test case (Claude-driven):**
- *Setup:* the file exists.
- *Action:* `grep -n "^- \*\*Status:\*\*" docs/decisions/0005-operation-envelope.md` and `grep -c "^[0-9]\+\. \*\*" docs/decisions/0005-operation-envelope.md`
- *Expected:* status line reads `proposed`; at least 10 numbered rules.
- *Pass signal:* both greps print the expected lines, exit 0.

**Completion criteria:**
- [x] File exists, follows the template's headings (Context, Decision, Options considered, Consequences)
- [x] Status `proposed`, "Proposed by: Rik's agent", Roadmap IDs `1.1`
- [x] All ten rules above are present
- [x] Options considered names at least: types in `core`; types in `sdk`; separate crate (chosen); hand-written JSON Schema with generated Rust (rejected by 0003 rule 5)

**Status:** [x]

**Notes:**

2026-12-14, worker-1.1, b50f4b8: status line `proposed`; 11 numbered rules (rules 1–10 plus rule 11, how code uses the types); four template headings; options cover core, sdk, separate crate (chosen), hand-written schema.

---

## Phase 1.2 · Check the draft against §13.3 and §23

**Goal:** every field and failure kind the spec names is accounted for in 0005, and nothing in 0005 contradicts 0003 or 0004.

**Deliverables:**
- A field-mapping table inside 0005 ("Spec term → envelope field"), covering §13.3's request list (project identity, session identity, operation name and version, input data, optional expected revision, scope, dry-run preference, idempotency key) and result list (status, revision before/after, destination acknowledgement, changed resources, warnings, evidence IDs, structured errors, which changes occurred in a partial result), plus §23's five failure kinds and four states

**Test case (Claude-driven):**
- *Setup:* Phase 1.1 done.
- *Action:* for each term in this list, `grep -n -i "<term>" docs/decisions/0005-operation-envelope.md`: `project`, `session`, `idempotency`, `dry`, `expected_revision`, `scope`, `revision_before`, `revision_after`, `acknowledgement`, `changes`, `warnings`, `evidence_ids`, `errors`, `capability_unavailable`, `permission_denied`, `not_connected`, `stale_revision`, `partially_applied`, `written`, `synced`, `integrated`, `verified`.
- *Expected:* every term found at least once in the mapping table.
- *Pass signal:* a loop over the 22 terms prints `22/22 found`.

**Completion criteria:**
- [x] 22/22 terms found
- [x] The record cites 0003 rules 5 and 8 and 0004 rules 3 and 4 and contradicts none of them
- [x] The spec, `ROADMAP.md` and phase files are unchanged (`git diff --stat origin/main -- BetterStudio_AI_Capability_Platform.md roadmap/ROADMAP.md roadmap/phases/` prints nothing)

**Status:** [x]

**Notes:**

22/22 terms found in 0005's mapping table; boss re-ran the grep against `sdk/protocol/src`, 22/22; spec, ROADMAP.md and phase files unchanged.
