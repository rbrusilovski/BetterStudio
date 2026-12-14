# Stage 2 · The protocol crate and its types

- **End-user goal:** a Phase 1 crate can `use betterstudio_protocol::{Request, OperationResult}` and turn either into JSON and back without losing anything.
- **Validation:** `cargo test -p betterstudio-protocol --locked` passes, including round-trip tests for a fully populated request and result, and the whole workspace still passes fmt, clippy and test.
- **Testing layer:** AUTONOMOUS.
- **Depends on:** stage 1.

---

## Phase 2.1 · Add the protocol crate (mechanical)

**Goal:** an empty `betterstudio-protocol` crate builds as a workspace member.

**Deliverables:**
- `sdk/protocol/Cargo.toml` (name `betterstudio-protocol`, workspace edition, rust-version and publish; deps `serde` with `derive`, `serde_json`, `schemars` from `[workspace.dependencies]`)
- `sdk/protocol/src/lib.rs` starting with the MSVC `compile_error!` guard every crate root carries (0004 rule 3)
- Root `Cargo.toml`: `"sdk/protocol"` added to `members`; `serde = { version = "1", features = ["derive"] }` added to `[workspace.dependencies]`
- `Cargo.lock` updated
- All of the above in **one commit labelled mechanical**

**Test case (Claude-driven):**
- *Setup:* clean checkout of the branch.
- *Action:* `cargo build -p betterstudio-protocol --locked` after updating the lockfile with a plain `cargo build`.
- *Expected:* builds with no warnings.
- *Pass signal:* exit 0, and `cargo metadata --format-version 1 --no-deps | grep -c '"name":"betterstudio-protocol"'` prints 1.

**Completion criteria:**
- [x] Crate builds; guard present (`grep -n compile_error sdk/protocol/src/lib.rs`)
- [x] One commit, message starts with `mechanical:`
- [x] No dependency besides `serde`, `serde_json`, `schemars`

**Status:** [x]

**Notes:**

0c18969 (`mechanical:`): `cargo build -p betterstudio-protocol --locked` exit 0; metadata count 1; guard present. At this commit only, cargo printed one `unused dependency schemars` warning for the empty crate (gone from c54da8e).

---

## Phase 2.2 · ID and revision types

**Goal:** typed, validated newtypes for every identifier the envelope carries, so a malformed ID can't be constructed or deserialized.

**Deliverables:**
- `sdk/protocol/src/ids.rs`: `ProjectId`, `SessionId`, `EvidenceId`, `IdempotencyKey`, `OperationName`, `OperationVersion`, `Revision`, following 0005 rule 6. Each has a fallible constructor (`TryFrom<String>` or `parse`), `Display`, `as_str` where it's a string, and `serde` that validates on deserialize (`#[serde(try_from = "String")]` or equivalent). Their JSON Schemas carry the same limits (`pattern`, `minLength`, `maxLength`, `minimum`) so a non-Rust reader enforces the same rules
- Unit tests in the same file

**Test case (Claude-driven):**
- *Setup:* Phase 2.1 done.
- *Action:* `cargo test -p betterstudio-protocol --locked ids::`
- *Expected:* tests cover, for each type, at least one valid value, the empty string, an over-long value and a value with a forbidden character; `OperationName` also rejects `Sync.Status`, `sync..status`, `.sync`, `sync.` and accepts `sync.status` and `animation.contact_analysis`; `OperationVersion` rejects 0.
- *Pass signal:* `test result: ok` with at least 7 tests run in `ids::` and 0 failed.

**Completion criteria:**
- [x] Test passes
- [x] Deserializing an invalid ID from JSON fails with a message naming the type (one test proves it)
- [x] Each type's schema has the limits (checked again in 4.3)

**Status:** [x]

**Notes:**

c54da8e: `cargo test -p betterstudio-protocol --locked ids::` → 11 passed, 0 failed; includes `deserializing_a_bad_id_names_the_type` and `schemas_carry_the_limits`.

---

## Phase 2.3 · Request and result envelope types

**Goal:** `Request` and `OperationResult` (plus `Operation`, `Status`, `Acknowledgement`, `Change`, `ChangeState`, `ResourceRef`, `Warning`, `OperationError`, `ErrorCode`) exist with exactly 0005's fields and serde names.

**Deliverables:**
- `sdk/protocol/src/envelope.rs` (or `request.rs` and `result.rs`), re-exported from `lib.rs`
- `serde(rename_all = "snake_case")` for enums; `deny_unknown_fields` on request types only (0005 rule 7); `dry_run` defaults to false; empty lists default to empty; `JsonSchema` derived on everything; doc comments on every public type and field (they become the schema `description`s)
- Round-trip tests in `sdk/protocol/tests/round_trip.rs`

**Test case (Claude-driven):**
- *Setup:* Phase 2.2 done.
- *Action:* `cargo test -p betterstudio-protocol --locked --test round_trip`
- *Expected:* a request and a result with every optional field set serialize and deserialize back equal; a minimal request (no optional fields) parses; a request with an unknown field fails; a result with an unknown field parses.
- *Pass signal:* `test result: ok`, at least 4 tests, 0 failed.

**Completion criteria:**
- [x] Test passes
- [x] Field names in the JSON match 0005's tables exactly (one test compares a serialized full request's sorted key list to a literal list)
- [x] `cargo clippy --workspace --all-targets --locked -- -D warnings` passes
- [x] Every public item has a doc comment (`#![warn(missing_docs)]` in `lib.rs`, clippy passes)

**Status:** [x]

**Notes:**

5822db7: `--test round_trip` → 7 passed, 0 failed (full round trips, exact sorted key lists, minimal request, unknown request field fails, unknown result field parses). `#![warn(missing_docs)]` on; clippy -D warnings passes.
