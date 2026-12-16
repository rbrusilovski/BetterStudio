# Stage 1 · The front-door design, written down

- **End-user goal:** Rik and Tay can read one page, proposed decision 0008, that says what the `betterstudio` CLI and the MCP server do, which commands change things, what each exit code means, how a Studio is chosen and remembered, and how CLI and MCP results stay the same, and accept or reject it.
- **Validation:** every §13.3 requirement the roadmap puts on 1.4 and 1.5 (JSON output, explicit project and session selection, stable exit codes, read-only vs changing, small families with cost, duration, side effects, permissions and editor need, same typed operations and equivalent results), 0006 rules 4–6 and 9 and 0007 rule 6 have a numbered rule in 0008 (Phase 1.2's check prints the mapping), and nothing in 0008 contradicts an accepted decision except the 0007 rule 6 amendment, which it names.
- **Testing layer:** AUTONOMOUS. The worker writes and checks the record; acceptance is a person's call (the non-blocking checkpoint after this stage, and Phase 7.5), not a test here.
- **Depends on:** nothing.

---

## Phase 1.1 · Draft decision 0008

**Goal:** `docs/decisions/0008-cli-and-mcp-server.md` exists with status `proposed` and states the design stages 2–5 build.

**Deliverables:**
- `docs/decisions/0008-cli-and-mcp-server.md`, from `docs/decisions/0000-template.md`, Roadmap IDs `1.4, 1.5` (shapes 1.6–1.9), "Proposed by: Rik", with numbered rules for:
  1. **Where the code lives:** the `betterstudio-cli` crate in `sdk/cli/` and its one `betterstudio` binary; the `frontdoor` module in `betterstudio-sdk` for what both front doors share; why the CLI crate may depend on `betterstudio-core` and the sdk may not (PLAN.md, Conventions).
  2. **One binary and the daemon:** `betterstudio daemon run` and `betterstudio-daemon run` call the same core function; `betterstudio-daemon` keeps its exit codes (0006 rule 5).
  3. **Commands:** the full list from PLAN.md's Assumptions, each marked read-only or changing, with what it sends to the daemon (which operation, which connection type: `hello` or `control_hello`).
  4. **Project and session selection:** `--project` (default: current folder) on every project command; one session per CLI command, opened `read_only` unless the command or `--write` needs `read_write`; `--session` is not offered because a session can't outlive its connection (0006 rule 8), and the record says so.
  5. **Output:** human text vs `--json`, exactly one JSON value on stdout, the result envelope unchanged for `op run`, generated schemas for the other commands' JSON.
  6. **Exit codes:** the table from PLAN.md's Assumptions, finalised, with the rule that a code never changes meaning once accepted and new codes go at the end. The CLI's codes are separate from `betterstudio-daemon`'s 0/1/3 and the record says how `betterstudio daemon run` maps onto them.
  7. **Starting the daemon:** who may start it (`connect`, `daemon start`, and `mcp` if kept), how (the CLI's own executable, detached, stderr to a per-user log file), how long it waits, what a race does; `doctor` and every read-only command never start it (0006 rule 5).
  8. **`connect`:** asks before `init` (`--init` when not interactive), chooses a Studio (`--studio` or a numbered list; never on its own, §13.1), writes `.betterstudio/studio.json`, shows `roots_outside_project` and the probe's readiness list (§13.2). States that it **amends 0007 rule 6** ("remembers the choice in the session") and why, as a call that is Rik's.
  9. **`doctor`:** its checks, that it adds no undo waypoint (probe without `studio_id`), and its JSON shape.
  10. **`sync status`:** what it reports before 1.6, and that it never shows anything as synced or verified that no operation acknowledged (§23).
  11. **New daemon operations:** `daemon.operations` (read-only; descriptor plus generated input and output schemas per operation, version included; allowed on sessions and control connections) and `sync.status` (read-only; needs a project session), with their inputs, outputs, duration classes and cost notes, as 0006 rule 9 registers them.
  12. **MCP server:** stdio transport, how a client starts it, one session for its lifetime, access level, reconnect after a daemon restart, never a control connection (0006 rule 4), and whether it starts the daemon (Rik's call).
  13. **MCP tool families:** the families and their operations, the tool input shape, what each description carries (§13.3), where the text comes from (the registry only, never Studio's tool descriptions, 0007 R27), read-only and destructive hints, `describe_operation`, and that `daemon.shutdown` is in no family.
  14. **Equivalence:** `structuredContent` equals the CLI's `--json` envelope; `isError` exactly when `failed`; which fields a comparison may ignore.
  15. **What 1.4 and 1.5 leave to later IDs:** PLAN.md's "Out of scope".
- A **Questions this record answers** table, like 0006's, mapping each §13.3 requirement, 0006 rules 4–6 and 9, 0007 rule 6 and the roadmap's 1.4 and 1.5 descriptions to the rule that answers it.
- **Options considered**, at least: CLI in the `betterstudio-sdk` crate vs a new `sdk/cli` crate vs in `core`; `clap` vs hand-parsed arguments; daemon found on `PATH` vs next to the CLI vs the same executable; Studio choice in a project file vs in daemon memory vs asked every time; one MCP tool per operation vs one per family vs one per family and side-effect class; MCP starts the daemon vs doesn't; stdio vs streamable HTTP.
- **Consequences** and **What would make us revisit**: at least an MCP client that can't handle the family input shape, the number of operations outgrowing per-family enums, Studio ids changing so often that `studio.json` is usually stale, and a second client (1.9) needing a CLI behaviour 0008 doesn't give.

**Test case (Claude-driven):**
- *Setup:* none.
- *Action:* `grep -n "^- \*\*Status:\*\* proposed" docs/decisions/0008-cli-and-mcp-server.md` and `grep -c "^[0-9]*\. \*\*" docs/decisions/0008-cli-and-mcp-server.md`
- *Expected:* the status line is found; at least 15 numbered rules; the headings match `0000-template.md`.
- *Pass signal:* both commands print a match (status line once, rule count ≥ 15), and `diff <(grep '^## ' docs/decisions/0000-template.md) <(grep '^## ' docs/decisions/0008-cli-and-mcp-server.md)` shows only headings 0008 adds.

**Completion criteria:**
- [x] Status is `proposed`; "Proposed by: Rik"
- [x] Every rule above is present and in plain words
- [x] The 0007 rule 6 amendment and every **Rik's call** from PLAN.md are named as calls that are Rik's
- [x] Questions table present; options and revisit list present

**Status:** [x]

**Notes:** PASS (boss re-checked 2026-12-16): `grep -n "^- \*\*Status:\*\* proposed"` → line 3; 15 numbered rules; headings match 0000-template.md; Calls that are Rik's list present. Summary sent to Rik 2026-12-16.

---

## Phase 1.2 · Check the draft against the spec and 0003–0007

**Goal:** proof that 0008 covers what it must and contradicts nothing accepted except what it names.

**Deliverables:** a check the worker runs and quotes in its report (not a committed file): for each term below, the 0008 rule that answers it.

**Test case (Claude-driven):**
- *Setup:* Phase 1.1 done.
- *Action:* for each of these, `grep -n -i -- "<term>" docs/decisions/0008-cli-and-mcp-server.md`: `betterstudio-cli`, `frontdoor`, `--json`, `--project`, `exit code`, `read-only`, `--write`, `doctor`, `connect`, `sync status`, `daemon stop`, `control_hello`, `--init`, `studio.json`, `0007 rule 6`, `roots_outside_project`, `daemon.operations`, `sync.status`, `stdio`, `describe_operation`, `duration`, `side effects`, `structuredContent`, `isError`, `clap`, `rmcp`. Then `git diff --stat origin/main -- BetterStudio_AI_Capability_Platform.md roadmap/ROADMAP.md roadmap/phases docs/decisions/000[0-7]*`.
- *Expected:* every term found in a rule; the diff is empty (no accepted record, the spec or the roadmap touched: 0007's amendment is proposed in 0008, and 0007 itself changes only when Rik accepts).
- *Pass signal:* 26/26 terms found, and the `git diff --stat` prints nothing.

**Completion criteria:**
- [x] 26/26 terms found, each quoted with its rule number in the report
- [x] No accepted decision, the spec, the roadmap or phase files changed
- [x] Any place 0008 reads 0006 or 0007 differently is listed in the report's "Design changes" line, not silently built

**Status:** [x]

**Notes:** PASS: 26/26 terms with rule numbers in worker report; `git diff --stat origin/main -- BetterStudio_AI_Capability_Platform.md roadmap/ROADMAP.md roadmap/phases docs/decisions/000[0-7]*` empty. Readings 0008 decides beyond the plan (daemon run keeps its own exit 3; doctor exits 0/8 only; studio_id filled only where required) are in the summary to Rik.
