# Stage 1 · The daemon design, written down

- **End-user goal:** Rik and Tay can read one page, proposed decision 0006, that says how agents reach the daemon, who may connect, how many daemons run, who starts and stops one, where project identity lives and what a session may do, and accept or reject it.
- **Validation:** every question 0003 rule 7 and 0005 rule 10 leave to 1.2 has a numbered rule in 0006, and every §13.6 path rule has a named test case in stage 2's plan (Phase 1.2's check prints the mapping).
- **Testing layer:** AUTONOMOUS. The worker writes and checks the record; acceptance is a person's call (the non-blocking checkpoint after this stage, and Phase 5.5), not a test here.
- **Depends on:** nothing.

---

## Phase 1.1 · Draft decision 0006

**Goal:** `docs/decisions/0006-core-daemon-and-channel.md` exists with status `proposed` and states the design stages 2–4 build.

**Deliverables:**
- `docs/decisions/0006-core-daemon-and-channel.md`, from `docs/decisions/0000-template.md`. Proposed by: Rik. Roadmap IDs: `1.2` (shapes 1.4, 1.5, F.2).

The record must decide, each in a numbered rule an agent can follow (the defaults are in PLAN.md's Assumptions; the worker may argue for a different answer in Options considered, but must then stop and report it to the boss before building on it):

1. **How many daemons:** one per OS user, serving several projects. Why not one per project.
2. **Channel:** Unix domain socket (macOS, Linux) and named pipe (Windows); newline-delimited UTF-8 JSON, one frame per line. The address for each OS: the socket path (per-user runtime or temp directory, inside a `betterstudio` directory with mode 0700; mind the 104-byte `sun_path` limit on macOS) and the pipe name (includes something unique to the user, such as a hash of the SID). An environment variable, `BETTERSTUDIO_DAEMON_ADDR`, overrides the address, for tests and for running two daemons side by side. Why not localhost HTTP or MCP over streamable HTTP as the main channel, and how F.2's localhost endpoint can still be added later (a second listener in front of the same dispatcher, with its own authentication).
3. **Who may connect:** the same OS user only. Unix: directory mode 0700, socket mode 0600, and the peer's UID checked on every accept (`UnixStream::peer_cred`). Windows: a security descriptor that grants access only to the current user's SID (not the default named pipe DACL, which also lets Everyone read), remote clients rejected, and `FILE_FLAG_FIRST_PIPE_INSTANCE` so another process can't create the pipe first.
4. **Frames:** the opening handshake (`hello` from the client: client name and version, protocol version, project root, access level asked for; `welcome` from the daemon: session ID, project ID, granted access, daemon version, frame cap; or a refusal with a 0005 error), then request and result envelopes (0005), one result per request, matched in order. Frame cap 16 MiB; what happens to an oversized frame (an error result if the frame can be tied to a request, then the connection closes). A malformed line gets an `invalid_request` result and the connection stays open.
5. **Lifecycle:** started explicitly (`betterstudio-daemon run`) in 1.2; 1.4's CLI may start it on `connect`, and `doctor` only reports, never starts it. One instance per address: a second one finds the first and exits with a stable exit code. A socket file left by a crash is detected (nobody answers) and replaced. Stops on Ctrl-C, SIGTERM or a `daemon.shutdown` operation from a `read_write` session; on stop it finishes in-flight requests up to a time limit, ends sessions and removes the socket file.
6. **Project identity:** `.betterstudio/project.json` in the project folder holds `format_version`, the `ProjectId` and the extra roots (relative or absolute), and the highest access level agents may get (`max_access`). Created only by an explicit `init` (1.4's `connect` asks the person, §13.2); the handshake on a folder without one is refused with a clear error. The project folder is always a root. Copying the folder copies the ID; 0006 says what happens when two open folders carry the same ID (the second is refused). Where evidence and other project data live stays with 1.8 (0003 rule 8).
7. **Path scoping:** every path an operation touches goes through one function that returns a checked path inside a root or `path_outside_project`. Rules: relative paths are relative to the project folder; `..` that leaves a root is refused even if it comes back; symlinks and junctions are resolved and the target must be inside a root; a path that doesn't exist yet is checked through its nearest existing ancestor; on Windows, verbatim (`\\?\`), device (`\\.\`), UNC and drive-relative (`C:foo`) paths, alternate data streams (`name:stream`), reserved device names (`CON`, `NUL`, `COM1`…) and trailing dots or spaces are refused; comparison follows the file system's case rules (case-insensitive on Windows and default macOS volumes). The check is done right before use and the plan says what it can't promise (a symlink swapped between the check and the use).
8. **Sessions and permissions:** a session per connection, never persisted. Access levels `read_only` and `read_write`; granted level is the lower of what the client asked for and the project's `max_access`. Each operation declares its side effects (rule 9); a `read_only` session running a changing operation gets `permission_denied`; an operation that needs a person's approval gets `approval_required` (no approval flow in 1.2). A request's `scope` narrows the session; it never widens it. The request's `project` and `session` must match the connection's, otherwise `permission_denied`.
9. **Operation registry:** every operation is registered once, with name, version, a one-line description, side effects (`read_only`, `changes_project`, `external`, `irreversible`), duration class (`instant`, `seconds`, `minutes`), cost note, whether an interactive editor is needed, and its typed input and output (schemas generated from the types). Both front doors list and call operations only through this registry (§13.3: same operations, equivalent results). Operations in 1.2: `daemon.status` (read-only), `project.info` (read-only: ID, roots, session access) and `daemon.shutdown`; test-only operations are registered only in tests.
10. **Idempotency:** keys kept in memory per project for the daemon's lifetime, capped at a stated count, oldest dropped first; same key and same request returns the first result, same key and a different request returns `invalid_request`; keys are lost on restart and the record says what that means for retries (0005 rule 2, §13.3).
11. **What 1.2 leaves to later IDs:** CLI commands, auto-start and exit codes (1.4); MCP tool families (1.5); the localhost HTTP endpoint (F.2); revisions, the conflict check and where project data lives (1.7, 1.8); serialising writes from several agents (1.10).

**Test case (Claude-driven):**
- *Setup:* the file exists.
- *Action:* `grep -n "^- \*\*Status:\*\*" docs/decisions/0006-core-daemon-and-channel.md` and `grep -c "^[0-9]\+\. \*\*" docs/decisions/0006-core-daemon-and-channel.md`
- *Expected:* status line reads `proposed`; at least 11 numbered rules.
- *Pass signal:* both greps print the expected lines, exit 0.

**Completion criteria:**
- [x] File exists, follows the template's headings (Context, Decision, Options considered, Consequences)
- [x] Status `proposed`, "Proposed by: Rik", Roadmap IDs `1.2`
- [x] All eleven rules above are present
- [x] Options considered names at least: socket and named pipe (chosen); localhost HTTP; MCP over streamable HTTP as the only channel; one daemon per project; project identity in a per-user folder instead of the project folder
- [x] Consequences has a "What would make us revisit" list

**Status:** [x]

**Notes:** Boss re-check 2026-12-14: 0006 Status proposed, 11 rules, template headings, five options, revisit list (commit 790d126).

---

## Phase 1.2 · Check the draft against the spec, 0003 rule 7 and 0005 rule 10

**Goal:** every question earlier records left to 1.2 is answered in 0006, and nothing in 0006 contradicts 0003, 0004 or 0005.

**Deliverables:**
- A table in 0006, "Questions this record answers", with one row per question and the rule that answers it: from 0003 rule 7 (channel, who may connect, one daemon per user or per project, who starts and stops it, what `doctor` reports when it isn't running, schemas for messages, room for F.2's localhost endpoint), from 0005 rule 10 and rule 2 (frame size cap, idempotency key retention), and from §13.6 (scoped paths, traversal, approval for irreversible actions).

**Test case (Claude-driven):**
- *Setup:* Phase 1.1 done.
- *Action:* for each term, `grep -n -i "<term>" docs/decisions/0006-core-daemon-and-channel.md`: `named pipe`, `unix domain socket`, `peer`, `SID`, `per user`, `doctor`, `F.2`, `frame`, `16 MiB`, `idempotency`, `handshake`, `project.json`, `max_access`, `read_only`, `read_write`, `permission_denied`, `approval_required`, `path_outside_project`, `symlink`, `traversal`, `alternate data stream`, `daemon.shutdown`.
- *Expected:* every term found at least once.
- *Pass signal:* a loop over the 22 terms prints `22/22 found`.

**Completion criteria:**
- [x] 22/22 terms found
- [x] The record cites 0003 rules 2, 7 and 8, 0004 rules 3 and 4, and 0005 rules 2, 10 and 11, and contradicts none of them
- [x] The spec, `ROADMAP.md`, phase files and other decisions are unchanged (`git diff --stat origin/main -- BetterStudio_AI_Capability_Platform.md roadmap/ROADMAP.md roadmap/phases/ docs/decisions/000[0-5]*` prints nothing)

**Status:** [x]

**Notes:** Boss re-check: 22/22 terms found; Questions table present; no diff to spec, ROADMAP, phases or 0000-0005 vs main 44491aa.
