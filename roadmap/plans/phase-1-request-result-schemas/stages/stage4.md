# Stage 4 · Generated schema files

- **End-user goal:** a TypeScript or Python tool, or an MCP client, can read `sdk/schemas/request-envelope.schema.json` and `result-envelope.schema.json` and check envelopes without any Rust.
- **Validation:** the golden examples from 3.3 are validated against the generated files by a general JSON Schema validator: every `.valid.json` passes; every `.invalid.json` whose rule a schema can express fails. Rules a schema can't express (cross-field rules in 3.2) are listed, so readers know they need the Rust `validate`.
- **Testing layer:** AUTONOMOUS.
- **Depends on:** stages 2 and 3.

---

## Phase 4.1 · Register the envelopes and generate the files

**Goal:** the schema registry lists both envelopes and `sdk/schemas/` holds their generated files.

**Deliverables:**
- `sdk/Cargo.toml`: depends on `betterstudio-protocol` (path)
- `sdk/src/schemas.rs`: `registry()` returns `request-envelope` and `result-envelope`, built with the settings in 0005 rule 9; the "provisional until 1.1" comments on `SchemaEntry` and `registry` replaced by the settled wording (0004 rule 4 said 1.1 settles the shape)
- `sdk/schemas/request-envelope.schema.json`, `sdk/schemas/result-envelope.schema.json`, written only by `cargo run -p betterstudio-sdk --bin gen-schemas`, in their **own commit labelled mechanical**
- `sdk/schemas/README.md` lists the two files and points at `sdk/protocol/`

**Test case (Claude-driven):**
- *Setup:* Phase 3.3 done.
- *Action:* `cargo run -p betterstudio-sdk --bin gen-schemas`, then `cargo test -p betterstudio-sdk --locked` and `cargo test -p betterstudio-sdk --locked --features test-preserve-order`
- *Expected:* gen-schemas prints `2 schema file(s) up to date`; `schemas_up_to_date` passes both ways; running gen-schemas a second time changes nothing (`git status --porcelain sdk/schemas` empty after commit).
- *Pass signal:* both test runs `test result: ok`, and the second gen-schemas run prints no `wrote`/`updated`/`removed` line.

**Completion criteria:**
- [x] Both test runs pass
- [x] Generated files committed in a mechanical commit, separate from the logic
- [x] Files are LF-only (`grep -c $'\r' sdk/schemas/*.json` prints 0 for each)

**Status:** [x]

**Notes:**

a14a41b (registry) and cce6d1c, 22feb9d (`mechanical:` generated files): gen-schemas wrote 2 files, second run no changes; sdk tests pass with and without `test-preserve-order`; 0 CR bytes; 'provisional' wording gone.

---

## Phase 4.2 · Schemas match what MCP clients see

**Goal:** proof that the generated files use the same schema settings rmcp 3.13.0 uses for tool input and output schemas, so 1.5's MCP tools and `sdk/schemas/` can't drift apart.

**Deliverables:**
- A short "MCP compatibility" section in 0005 citing the exact rmcp 3.13.0 source lines that build tool schemas (from the crate source on crates.io or docs.rs, version pinned), and stating any difference found
- A test in `sdk` (or `sdk/protocol`) asserting the top of each file: `"$schema": "https://json-schema.org/draft/2020-12/schema"`, `"type": "object"` at the root (MCP requires an object input schema), and that the result schema was generated with `for_serialize` (for example a field with `#[serde(default)]` is not `required` in the request schema; check the actual schemars 1 behaviour rather than assuming)
- No rmcp dependency is added in 1.1; the check reads rmcp's source once and records it

**Test case (Claude-driven):**
- *Setup:* Phase 4.1 done.
- *Action:* `cargo test -p betterstudio-sdk --locked mcp_compat` (or the test's name)
- *Expected:* assertions above hold for both files.
- *Pass signal:* `test result: ok`, 0 failed.

**Completion criteria:**
- [x] Test passes
- [x] 0005's MCP section cites rmcp 3.13.0 by file and line, or says plainly it could not be checked and why (then this phase is INCONCLUSIVE, not PASS)

**Status:** [x]

**Notes:**

a546a1c: `mcp_compat` → 3 passed. 0005 cites rmcp-3.13.0 `src/handler/server/common.rs` lines 21/31/38/44/74 and `src/model/tool.rs` 242/249 (crate SHA-256 matches the 0.4 spike lockfile). Difference recorded: rmcp strips the top-level title and description.

---

## Phase 4.3 · Examples validate against the files outside Rust's types

**Goal:** the checked-in schema files themselves accept and reject the golden examples, using a general validator that knows nothing about the Rust types.

**Deliverables:**
- `jsonschema` (MIT) as a **dev-dependency** of `betterstudio-protocol` or `betterstudio-sdk`, pinned in `[workspace.dependencies]`, default features off if that drops network or file resolvers it doesn't need
- `tests/schema_files.rs`: loads `sdk/schemas/*.schema.json` from disk (not from the registry), validates every file in `sdk/protocol/examples/`. Every `.valid.json` must pass. Every `.invalid.json` is marked in the test's table as either `schema` (the file must fail schema validation) or `rust-only` (a cross-field rule the schema can't express; the file must pass the schema and fail Rust `validate`)
- The `rust-only` list is copied into 0005 under "What the schema files don't check"

**Test case (Claude-driven):**
- *Setup:* Phase 4.2 done.
- *Action:* `cargo test --workspace --locked --test schema_files`
- *Expected:* unknown-field, bad-ID and zero-version examples fail the schema; cross-field result rules are marked `rust-only`.
- *Pass signal:* `test result: ok`, and the test asserts at least 3 invalid files are rejected by the schema.

**Completion criteria:**
- [x] Test passes
- [x] Dependency named with purpose and license in the worker's report
- [x] Full workspace: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, and `cargo test -p betterstudio-sdk --locked --features test-preserve-order` all pass

**Status:** [x]

**Notes:**

216718a: `--test schema_files` → 9 valid pass, 8 invalid rejected by the schema, 13 rust-only (listed in 0005); ID patterns cross-checked against the Rust parser. Boss re-ran the full chain on 22feb9d: CHAIN-OK.
