# LIVE.md run — what was seen in Studio and on screen

Run on 2026-12-16 against `claude/project-thread-4361fv` at 7e89b39e6375f2cc51891ed7aab594878f0df013 (macOS, Apple silicon). Studio steps were done by Claude driving Studio's UI; the CLI steps were run by Ricky in Terminal. Exit codes are in each folder's `exits.txt`.

## Part A: Script Sync (`fixture-run-a`)

- **Step 0:** `A1 exit 0`, `s0 exit 0`, `fixture-place/1 fixture-run-a.rbxlx`.
- **A2:** I chose ServerScriptService › Script Sync › Sync to… › `/tmp/bs-live-sync/scripts` › Save to Folder. No Keep Studio / Keep Disk dialog appeared. `ls` listed `FixtureDoor.legacy.luau`, `FixtureDoorLogic.luau` and `UnitTestRunner.legacy.luau`.
- **Steps 1–3:** all exited 0, and the fields matched the page.
  - s1: each file has its studio_path, class_name (Script / ModuleScript / Script) and `untracked`, with no `last_state`.
  - s2: FixtureDoor and FixtureDoorLogic are `integrated`; UnitTestRunner is `synced` / `disabled`.
  - s3: `succeeded`, `readback`, `integrated`, `studio_checked` true, change modified/integrated.
  - In Studio, FixtureDoorLogic's last line was `-- BetterStudio live check`.
- **Step 4:** I typed `-- edited in Studio` on the last line of FixtureDoorLogic in Studio's editor. The editor offered an autocomplete suggestion, which I dismissed.
  - s4 exited 6: `failed`, `stale_revision`, current ≠ expected revision, change `planned`. The two `shasum` lines were identical.
  - **Script Sync saved the file without a trailing newline.** The `tail` output ran straight into the next line.
- **5a:** I chose Script Sync › Stop Sync. The "Script Sync Disabled" dialog offered **Done** / **Delete Folder(s)**; I chose Done.
- **5b and 5c:** s5a exited 0. s5b exited 4: `partially_applied`, `destination`, `written` / `not_synced_yet`, `timeout` with retriable true, change modified/written. s5c exited 0, with FixtureDoorLogic `written` / `not_synced_yet`.
- **5d:** I chose Sync to… and the same `scripts` folder. A dialog appeared: "Instances in Studio don't match files on disk. Choose a version to keep", with **Studio version** / **Disk version** tabs.
  - The Studio tab listed "Modify 1 file: …/scripts/ServerScriptService/FixtureDoorLogic.luau".
  - The Disk tab listed "Modify 1 instance: ServerScriptService/FixtureDoorLogic".
  - I chose **Keep Disk version**.
- **5e:** s5e exited 0, and FixtureDoorLogic was `integrated`.
  - **Differs from the page:** Studio's line 24 reads `-- edited in Studio-- written while sync was off`, all on one line. The `edit` helper appends to a file that has no trailing newline (Script Sync wrote it that way in step 4).
- **Step 6 (Claude Code):** `/mcp` showed 5 betterstudio tools: project and Read Studio (read-only), Change Studio and Change script files (destructive), Describe operation (read-only). Screenshots of all three prompts were sent separately.
  - P1: one betterstudio call. It reported two `integrated` scripts, plus UnitTestRunner "synced, but disabled".
  - P2: it searched 1 pattern, read 1 file, called betterstudio 3 times and ran 1 shell command. It reported `integrated` with a readback, not "verified". It kept the `, got {liftStuds}` part of the message. Studio line 9 now reads ``error(`liftStuds must be greater than 0, got {liftStuds}`)``. Its summary doesn't say what the shell command was.
  - P3: it explained `Enabled = false` / reason `disabled`, so the script is `synced` but not `integrated`.
- **Q1 and Q2, first try: a bug in LIVE.md.** `run q1 … --input "@q1.json"` sends its output to the same `q1.json`, so the shell empties the input before betterstudio reads it. Both exited 2 with `invalid_request` "--input isn't valid JSON: EOF". Those `q1 exit 2` / `q2 exit 2` lines are in exits.txt. I reran both with `q1-in.json` / `q2-in.json` as the inputs.
- **Q1 (CRLF):** q1 exited 0 with `integrated`. The bytes on disk were `b'return "crlf"\r\n-- second line\r\n'`, so Script Sync left them alone. Studio made a `LiveCrlf` ModuleScript whose Source has LF endings. q1c was `integrated`.
- **Q2 (empty script):** q2 exited 4: `partially_applied`, `written`, `capability_unavailable`: "Studio's MCP server answered script_read with something other than a line-numbered script". q2c was `not_checked` / `capability_unavailable`.
  - Studio did make an empty `LiveEmpty` ModuleScript (Source "").
  - Studio MCP's `script_read` returns no output at all for an empty script.
- **Q3 (path case):** `q3` showed the fixture scripts `integrated` with the lower-case `serverscriptservice` mapping, so Studio matches paths case-insensitively. q3a: `replaced` true, plus the expected folder-name warning. q3b: `replaced` true, with no warning.
- **7a:** Edit › Undo once (macOS doesn't name the step). It **removed `LiveEmpty`** from the Explorer, so Script Sync's script creation adds an undo waypoint.
  - Script Sync was still on, so `LiveEmpty.luau` was deleted from disk as well. A later `ls` showed only `FixtureDoor.legacy`, `FixtureDoorLogic`, `LiveCrlf` and `UnitTestRunner.legacy`.
- **7b:** Stop Sync, then **Done**, then File › Close Place › **Don't Save**.
- **7c:** s7 exited 0 with `outcome` `stopped`.

## Part B: Rojo (`fixture-run-b`)

- **Rojo:** 7.8.0. Rokit had Rojo but no global tool entry ("Failed to find tool 'rojo' in any project manifest"), so `rokit add --global rojo-rbx/rojo` was run first. The plugin showed a banner saying Rojo 7.8.0 had been published.
- **Plugin:** the plugin itself offered "Project 'bs-live-rojo' is serving at localhost:34872. Would you like to connect?" I pressed Connect.
  - Its "Confirm sync for project 'bs-live-rojo'" dialog listed only additions: ServerScriptService › LiveRojo › RojoModule, RojoProbe. I pressed Accept.
- **Fixture check: fails by design of the page's order.** B4 and r0 both exited 0, but r0 reported `fixture-place/1 bs-live-rojo`. Rojo's initial sync renames the DataModel to the project's `"name"`, so `place_name` can never start with `fixture-run-` once Rojo is connected first. The chosen Studio was still `/tmp/bs-fixture/fixture-run-b.rbxlx`. Ricky chose to continue.
- **R1–R3:** all exited 0. R1: tool `rojo`, `default.project.json`, both files with the expected studio_path and class_name, `untracked`, no `last_state`. R2: both `integrated`. R3: `succeeded`, `readback`, `integrated`. In Studio, LiveRojo.RojoModule ends with `-- BetterStudio Rojo check`. No timing was captured, because zsh `time` prints nothing for a shell function.
- **R4:** after Ctrl+C on `rojo serve`, r4a exited 0. r4 exited 4: `partially_applied`, `timeout`, `written` / `not_synced_yet`, change modified/written. r4c exited 0, with RojoModule `written` / `not_synced_yet`.
- **R5:** the plugin's session ended when `rojo serve` stopped (its "Connected" notice was gone). File › Close Place › **Don't Save**. The `daemon stop` result is in r5.json.

## Changes LIVE.md needs

1. Q1 and Q2: name the input files apart from the `run` output (`q1-in.json`).
2. Part B: run the fixture check before connecting Rojo, or accept the Rojo project name as `place_name`.
3. The `edit` helper: add a newline if the file doesn't end with one, because Script Sync saves without one.
4. Inline `# comments` in commands meant for pasting break in zsh.
