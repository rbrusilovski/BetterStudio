# Stage 1 · Boss loop ready

- **End-user goal:** Rik can start a boss Claude Code session in the repo that launches a worker subagent in its own git worktree, and that worker can see the open Studio place.
- **Validation:** Phase 1.4's dry run. The boss starts one worker in a worktree; the worker reports its branch, confirms `AGENTS.md` is present, lists the open Studio place through MCP, and changes nothing. Rik's main checkout is unchanged afterwards.
- **Testing layer:** HUMAN-INTERRUPTED. Phase 1.1: Rik installs the CLI in his own terminal. Phase 1.2: Rik connects Studio to Claude Code and keeps Studio open with the throwaway place.
- **Depends on:** nothing.

---

## Phase 1.1 · Install the Claude Code CLI on Rik's Mac

**Goal:** the `claude` command runs in Rik's terminal.

**Deliverables:**
- Claude Code installed with the native installer, binary at `~/.local/bin/claude`
- `~/.local/bin` on Rik's `PATH` in `~/.zshrc`

**Test case (human, guided by Claude):**
- *Setup:* Terminal open on Rik's Mac.
- *Action:* run `curl -fsSL https://claude.ai/install.sh | bash`. If `claude --version` then says `command not found`, run `echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.zshrc && source ~/.zshrc` (from <https://code.claude.com/docs/en/troubleshoot-install.md>).
- *Expected:* `claude --version` prints a version number.
- *Pass signal:* `claude --version` exits 0 and prints a version.

**Completion criteria:**
- [x] `claude --version` prints a version
- [x] `claude` started once in `~/Claude Code/BetterRobloxStudio` and the workspace-trust prompt accepted
- [x] Rik signed in when prompted

**Status:** [x]

**Notes:** 2026-12-11: `claude --version` → 2.1.346. Install and sign-in were already done before the boss session started.

---

## Phase 1.2 · Connect Claude Code to Studio's MCP server

**Goal:** a Claude Code session started in the repo can call Studio's built-in MCP tools.

**Deliverables:**
- Studio's MCP server registered with Claude Code, using Studio's Quick connect entry for Claude Code CLI, or pointing Claude Code at `/Applications/RobloxStudio.app/Contents/MacOS/StudioMCP`
- Studio open with the throwaway place (a new Baseplate, currently named `Place1`, never saved)

**Test case (human, guided by Claude):**
- *Setup:* Studio open with the throwaway place; Assistant → … → Manage MCP Servers shows "Enable Studio as MCP server" on.
- *Action:* in the repo, run `claude`, type `/mcp`, then ask "List my open Roblox Studio instances."
- *Expected:* `/mcp` shows the Studio server as connected; Claude names the throwaway place; Studio's MCP status no longer says "No clients connected".
- *Pass signal:* the answer includes the throwaway place's name and a Studio instance ID.

**Completion criteria:**
- [x] `/mcp` lists the Studio server as connected
- [x] `list_roblox_studios` returns the throwaway place
- [x] Studio shows at least one connected client
- [x] Nothing in the place was changed or saved

**Status:** [x]

**Notes:** If the Studio tools don't appear, turn on "Claude Code CLI" under Quick connect in Studio's Assistant settings and restart Claude Code. Record which method worked; the 0.2 write-up needs it.

---

## Phase 1.3 · Prepare the main checkout

**Goal:** the main checkout is on this plan's branch (or on `main` after it merges), worktrees won't show up as untracked files, and GitHub works from the terminal.

**Deliverables:**
- Main checkout at `~/Claude Code/BetterRobloxStudio` on `rik/plan-phase-0-0.1-0.3`, or on `main` once this plan is merged
- `.claude/worktrees/` ignored by git (added to `.gitignore` in the same PR as this plan)

**Test case (Claude-driven, run by the boss):**
- *Setup:* boss session started in the main checkout.
- *Action:* run `git fetch origin && git status -sb && git check-ignore -v .claude/worktrees/probe && gh auth status`.
- *Expected:* branch shown is the plan branch or `main` with no local changes; `check-ignore` names the `.gitignore` line; `gh` reports a logged-in account.
- *Pass signal:* all four commands exit 0.

**Completion criteria:**
- [x] Main checkout clean and on the right branch
- [x] `.claude/worktrees/` is ignored
- [x] `gh auth status` exits 0
- [x] `roadmap/plans/phase-0-survey-and-studio-bridge/` is readable from the main checkout

**Status:** [x]

**Notes:** The file `.git/bootstrap.bundle` is a leftover from copying the repo onto the Mac. It's inside `.git`, so git ignores it; leave it or delete it by hand.

---

## Phase 1.4 · Boss dry run with one worker

**Goal:** the boss can start a worker subagent in its own worktree, and the worker can read the repo and see Studio without changing anything.

**Deliverables:**
- One dry-run report from a worker named `worker-dryrun`, kept in the boss session's notes for Phase 5.4

**Test case (Claude-driven, run by the boss):**
- *Setup:* Phases 1.1–1.3 done; Studio open with the throwaway place.
- *Action:* the boss starts a general-purpose subagent with `isolation: worktree`. The subagent runs `pwd && git rev-parse --abbrev-ref HEAD && test -f AGENTS.md && echo AGENTS_OK`, calls `list_roblox_studios` (read-only), and returns. The boss then runs `git status --short` in the main checkout.
- *Expected:* `pwd` is under `.claude/worktrees/`; `AGENTS_OK` printed; the Studio list includes the throwaway place; the main checkout shows no changes.
- *Pass signal:* the report contains a `.claude/worktrees/` path, `AGENTS_OK`, and the place name, and `git status --short` in the main checkout prints nothing.

**Completion criteria:**
- [x] Worker ran in a worktree under `.claude/worktrees/`
- [x] Worker could read `AGENTS.md`
- [x] Worker could call a read-only Studio tool
- [x] Main checkout unchanged
- [x] Dry-run worktree removed (clean worktrees are removed automatically; check with `git worktree list`)

**Status:** [x]

**Notes:** 2026-12-11 dry-run report: pwd `/Users/rikbrus/Claude Code/BetterRobloxStudio/.claude/worktrees/agent-add8bfe0384541792`, branch `worktree-agent-add8bfe0384541792`, AGENTS_OK, Studio Place1 (id 5f128d87…, Edit, persistedToCloud false), changes none. Then `git status --short` in main printed nothing and `git worktree list` showed only main.
