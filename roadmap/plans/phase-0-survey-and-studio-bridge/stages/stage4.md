# Stage 4 · 0.3 Build vs. reuse Roblox's Studio MCP

- **End-user goal:** Rik and Tay can accept or reject one written recommendation on how BetterStudio talks to Studio: Roblox's built-in MCP server, a custom plugin bridge, or both behind one adapter. Every point in it ties back to a spec requirement and to evidence.
- **Validation:** the 0.3 PR contains `docs/survey/0.3-build-vs-reuse.md` and `docs/decisions/0001-studio-bridge-route.md` (status `proposed`). The decision has a requirement-by-requirement table where every row names a spec section, the built-in server's answer, the plugin bridge's answer, and the evidence for each (a 0.2 evidence file, a doc link, or "not tested"). It ends with a "Consequences for 0.4" section Tay can act on.
- **Testing layer:** HUMAN-INTERRUPTED. Phase 4.4 is optional and needs Rik's approval to install a test plugin into Studio's local plugins folder. Accepting the decision is Rik's and Tay's call, outside this stage.
- **Depends on:** stage 1. Phases 4.2, 4.4 and 4.5 also need stage 3's PR to be open, because they use its evidence.
- **Workers:**
  - `worker-0.3a` does Phases 4.1 and 4.3 in wave 1. Desk research only; it must not call Studio tools.
  - `worker-0.3b` does Phases 4.2, 4.4 and 4.5 in wave 2.
  - Both use branch `rik/0.3-build-vs-reuse`. Brief: [`boss/briefs/0.3.md`](../boss/briefs/0.3.md).

---

## Phase 4.1 · What BetterStudio needs from a Studio bridge

**Goal:** a checklist of what the spec requires of the Studio connection, so the comparison is judged against the spec and not against taste.

**Deliverables:**
- `## Requirements` section in `docs/survey/0.3-build-vs-reuse.md`: a table with columns ID · Requirement · Spec section · Needed by roadmap item · Must or nice-to-have

**Test case (Claude-driven):**
- *Setup:* worktree on `rik/0.3-build-vs-reuse`.
- *Action:* read spec §13.1–13.3, §13.6, §23, §24 and §26, plus roadmap items 1.2, 1.3, 1.6, 1.7, 1.10, 3.5, 4.1–4.3, and write one row per distinct requirement. At least cover: tree and property reads; property writes with destination acknowledgement; expected-revision conflict checks; stable object IDs; capability and build probing; the five §23 failure categories; several agents at once; script sync alongside Rojo or Script Sync; playtest and input; observation captures; asset import with read-back; no dependency on undocumented native interfaces; scoped permissions with no publishing; local and offline use; Windows-first support.
- *Expected:* every row cites a section that exists in the spec.
- *Pass signal:* at least 15 rows, and every cited `§` number appears as a heading in the spec. The check is a short script that greps each cited number against `grep '^#' BetterStudio_AI_Capability_Platform.md`, with its output pasted into the PR.

**Completion criteria:**
- [x] At least 15 requirement rows, each with a spec section
- [x] Must and nice-to-have marked, with nice-to-have only where the spec allows it
- [x] Section-reference check output saved for the PR

**Status:** [x]

**Notes:** worker-0.3a, in https://github.com/rbrusilovski/BetterStudio/pull/3 (merged as 4adfa15). 30 rows (R01–R30). Only R29 is nice-to-have; R12 is Must but scheduled non-pivotal. Section check: `docs/survey/0.3-evidence/4.1-section-check.txt`.

---

## Phase 4.2 · Map the built-in Studio MCP server against those needs

**Goal:** for each requirement, what the built-in server does, backed by 0.2's evidence where it exists and docs where it doesn't.

**Deliverables:**
- `## Built-in Studio MCP server` section in the write-up: the tool families, how it's turned on, platform support (macOS and Windows), the data-sharing notice Studio shows when a third-party client connects, and what Roblox says about its future (the older standalone server is no longer developed; check the `Roblox/studio-rust-mcp-server` README for any stated plan to open-source the built-in one, and quote it with the date read)
- A "Built-in MCP" column filled in the requirements table, with evidence for each cell

**Test case (Claude-driven):**
- *Setup:* Phase 4.1 done; the 0.2 PR open (fetch its branch to read `spikes/studio-bridge/evidence/` and `docs/survey/0.2-studio-bridge-spike.md`).
- *Action:* fill each row from 0.2 evidence first, then <https://create.roblox.com/docs/studio/mcp>. Read-only Studio tools (`list_roblox_studios`, `search_game_tree`, `inspect_instance`, `get_studio_state`) may be called to fill gaps; nothing that changes the place.
- *Expected:* no empty cells; each cell says "yes", "no", "partly" or "unknown", plus an evidence reference.
- *Pass signal:* a check that every table row has a non-empty Built-in MCP cell and evidence cell passes; the output goes into the PR.

**Completion criteria:**
- [x] Every requirement row has a built-in answer and evidence
- [x] Anything marked "yes" is backed by a 0.2 evidence file or a doc quote; tested behaviour is labelled as tested
- [x] Gaps listed plainly, for example no expected-revision support or no dedicated property-write tool, if the evidence shows them
- [x] No Studio writes made

**Status:** [x]

**Notes:** worker-0.3b, in https://github.com/rbrusilovski/BetterStudio/pull/3 (merged as 4adfa15). Table check 30/30 PASS; read-only Studio calls in `docs/survey/0.3-evidence/4.2-readonly-checks.txt`. The data-sharing notice was not seen first-hand.

---

## Phase 4.3 · Assess a custom plugin bridge

**Goal:** a realistic picture of what a BetterStudio-owned Studio plugin bridge would take, what it would add, and what it would cost to maintain.

**Deliverables:**
- `## Custom plugin bridge` section in the write-up covering:
  - the usual design: a Studio plugin talking to a local service over HTTP on localhost
  - Roblox's own open-source reference, the no-longer-developed `Roblox/studio-rust-mcp-server`, and its license
  - plugin permissions for HTTP requests
  - where plugins install on macOS and Windows
  - how it would deliver revisions and stable IDs
  - distribution and update
  - what breaks when Studio updates
- A "Plugin bridge" column filled in the requirements table, marked "design" (not tested) unless Phase 4.4 runs

**Test case (Claude-driven):**
- *Setup:* Phase 4.1 done.
- *Action:* research from official Roblox docs and the reference repository; fetch every link and record status codes.
- *Expected:* every requirement row has a plugin-bridge answer; every source link returned 200.
- *Pass signal:* the plugin column has no empty cells, and the link-check output (URL → status) is pasted into the PR.

**Completion criteria:**
- [x] Every requirement row answered for the plugin bridge
- [x] Licenses of any reference code named
- [x] Rough effort estimate (small, medium or large per requirement), labelled as an estimate
- [x] No Studio tools called in this phase

**Status:** [x]

**Notes:** worker-0.3a, in https://github.com/rbrusilovski/BetterStudio/pull/3 (merged as 4adfa15). Reference repo is MIT and archived. R16, R17 and R19 are rated L with no documented plugin route; R14 (our service as the bridge client) is likely the deciding row. The macOS plugin path is unverified. Links: `docs/survey/0.3-evidence/4.3-link-check.txt`.

---

## Phase 4.4 · Minimal plugin bridge prototype (optional)

**Goal:** turn one or two "design" cells into tested facts, for example whether a local plugin can report a change counter or survive a Studio restart. Only if Phases 4.2 and 4.3 leave a must-have requirement that only a plugin could meet.

**Deliverables:**
- `spikes/studio-bridge/plugin-probe/`: a tiny plugin plus a local listener, with a README
- `spikes/studio-bridge/evidence/plugin-probe.json`

**Test case (human-approved, Claude-driven):**
- *Setup:* Rik approves, through the boss, copying the plugin file into Studio's local plugins folder (macOS: `~/Documents/Roblox/Plugins/`). Nothing is published to Roblox.
- *Action:* start the listener, restart Studio, open the throwaway place, have the plugin report the requirement under test, record the result, then remove the plugin file.
- *Expected:* the listener receives the plugin's report.
- *Pass signal:* `plugin-probe.json` contains the reported value and a timestamp, and the plugin file is gone from the plugins folder afterwards.

**Completion criteria:**
- [x] Run only with Rik's explicit approval; otherwise NOT RUN with the reason
- [x] Plugin removed (n/a) afterwards; place not saved or published
- [x] Result written into the requirements table as tested

**Status:** [x]

**Notes:** NOT RUN (optional): no must-have row needs a plugin to settle it, and Rik did not approve an install. Nothing was installed.

---

## Phase 4.5 · Write decision 0001 and open the 0.3 PR

**Goal:** a proposed decision record with one clear recommendation, plus one PR for 0.3.

**Deliverables:**
- `docs/decisions/0001-studio-bridge-route.md` from the template, status `proposed`, Roadmap IDs `0.3, 1.3`. Options considered at least:
  - A. built-in MCP only
  - B. custom plugin bridge only
  - C. built-in MCP behind a BetterStudio Studio adapter, with a plugin only for proven gaps
  - D. fork the old standalone Rust server
- Sections: Context, Decision, Options considered, Consequences, **Consequences for 0.4 (stack)**, **What would make us revisit**
- Branch `rik/0.3-build-vs-reuse` pushed; PR titled `0.3: Build vs. reuse Roblox's Studio MCP`

**Test case (Claude-driven):**
- *Setup:* Phases 4.1–4.3 done (4.4 optional); 0.2 PR open.
- *Action:* write the decision; run `grep -n 'Status:\*\* proposed' docs/decisions/0001-*.md && grep -n '^## Consequences for 0.4' docs/decisions/0001-*.md`; push; open the PR; `gh pr view --json body,url`.
- *Expected:* both greps match; the PR says `completes 0.3` (the decision is recorded; acceptance is Rik's and Tay's), links the 0.2 PR, and lists each phase's check as PASS, FAIL, NOT RUN, BLOCKED or INCONCLUSIVE.
- *Pass signal:* both greps print a line, and `gh pr view` returns a URL whose body contains `0.3`, `0001` and `Rik's agent`.

**Completion criteria:**
- [x] One recommendation, stated so an agent can follow it
- [x] Every requirement row traced to evidence or marked "not tested"
- [x] "Consequences for 0.4" names what the stack must support (for example a maintained MCP client library, if the recommendation uses the built-in server)
- [x] Decision left `proposed`; the PR asks Rik and Tay to accept or reject
- [x] PR URL returned to the boss

**Status:** [x]

**Notes:** https://github.com/rbrusilovski/BetterStudio/pull/3. Option C is recommended. Both greps matched (lines 3 and 89). Rik accepted decision 0001 on 2026-12-11.
