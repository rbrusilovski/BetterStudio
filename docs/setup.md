# Setting up a machine

What a Windows or macOS machine needs to build and test BetterStudio's Rust workspace. The toolchain choices come from [decision 0003](decisions/0003-core-service-stack.md); the commands you then run are in [`AGENTS.md`](../AGENTS.md), "Verify your work".

## Windows

1. **Visual Studio Build Tools** with the MSVC x64/x86 build tools and a Windows 11 SDK. On Tay's machine (Windows 10) the 2026 Build Tools installer from `https://aka.ms/vs/stable/vs_buildtools.exe` ran with
   `--add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --add Microsoft.VisualStudio.Component.Windows11SDK.28000`
   and installed MSVC 14.52 and SDK 10.0.28000 in about 23 minutes. rustup's guide says Build Tools requires that you already have a license to the Community, Professional or Enterprise edition of Visual Studio; check that those terms fit you. If your Windows user folder's name has a space, see step 5 afterwards.
2. **rustup** from [rustup.rs](https://rustup.rs), with the default host `x86_64-pc-windows-msvc`. If you installed it with another host, run `rustup set default-host x86_64-pc-windows-msvc`. If `cargo` isn't found afterwards, add `%USERPROFILE%\.cargo\bin` to `PATH`.
3. **Don't use the GNU toolchain** (`x86_64-pc-windows-gnu`). Current Windows crates need a GNU assembler it doesn't ship, and the workaround with LLVM's `dlltool` produced a program that crashed before `main`. The details are in [`spikes/stack-0.4/evidence/toolchain-notes.md`](../spikes/stack-0.4/evidence/toolchain-notes.md). BetterStudio's crates stop a GNU build with an error that points to this page.
4. **Long paths.** Some repo paths get deep. Clone with `git -c core.longpaths=true clone https://github.com/rbrusilovski/BetterStudio.git`, run `git config core.longpaths true` inside the clone, and keep the clone on a short path.
5. **A space in your user folder's name** (`C:\Users\First Last`). The Build Tools install in step 1 can leave a file named `C:\Users\First`: on one machine (2026-12-12) it ran the Visual C++ Redistributable with `/log %TEMP%\dd_setup_….log` without quotes, and the redistributable wrote its log to `C:\Users\First`, plus `First_000_vcRuntime*.log` files beside it. While that file exists, any program that starts something in your user folder without quotes gets that file instead and fails with error 193 ("not a valid Win32 application"). Roblox's installer does that when it updates Studio, so Studio stays on its old build: its log in `%LOCALAPPDATA%\Roblox\logs` says `InstallerFailedToLaunchItself` with error code 193. The preflight in [Check Studio before a live run](#check-studio-before-a-live-run-windows) finds the file, and its `-Fix` renames it.

## macOS

1. Apple's command-line developer tools: `xcode-select --install`.
2. **rustup** from [rustup.rs](https://rustup.rs).

CI builds and tests on macOS for every PR; these two steps haven't been written down from a real Mac setup yet.

## Both

From the repo root, install the toolchain that `rust-toolchain.toml` pins (Rust 1.100.1 with `rustfmt` and `clippy`). The command works the same in Windows PowerShell, Command Prompt and macOS shells, with rustup 1.28 or later; rustup.rs installs a current version.

```sh
rustup toolchain install
```

Then `rustup show` should report the active toolchain as `1.100.1-<host>`, overridden by `rust-toolchain.toml`. On Windows the host must be `x86_64-pc-windows-msvc`. Finish with the three commands in "Verify your work" in [`AGENTS.md`](../AGENTS.md).

## Install the CLI

From the repo root, on either OS:

```sh
cargo install --path sdk/cli --locked
```

This builds the `betterstudio` command and puts it in Cargo's bin folder (`~/.cargo/bin` on macOS, `%USERPROFILE%\.cargo\bin` on Windows), which rustup adds to `PATH`. `betterstudio --help` lists its commands; [`sdk/cli/README.md`](../sdk/cli/README.md) says what each does. To use a build without installing it, run `cargo build -p betterstudio-cli --locked` and use `target/debug/betterstudio` (`target\debug\betterstudio.exe` on Windows) wherever these steps say `betterstudio`.

**After an update**, run `betterstudio daemon stop` once. A daemon that is still running is the old version, and it goes on until it is stopped, so agents would miss what is new.

Then set up a game folder with `betterstudio connect` in it (it asks before writing `.betterstudio/` and asks which Studio to use).

## Check Studio before a live run (Windows)

The live checks (`core/LIVE.md`, `sdk/cli/LIVE.md`, `sdk/cli/LIVE-LOOP.md`, `adapters/filesystem/LIVE.md`, `adapters/studio/tests/LIVE.md`, `verification/LIVE.md`) need a current Studio whose MCP tools match BetterStudio's tool contract (`adapters/studio/contract/studio-mcp-tools.json`, [decision 0007](decisions/0007-studio-adapter.md) rule 5). With Studio open, from the repo root in Windows PowerShell:

```powershell
powershell -NoProfile -File adapters\studio\tests\windows-preflight.ps1
```

If your execution policy blocks scripts, add `-ExecutionPolicy Bypass` before `-File` for that run. Each check prints PASS, WARN, FAIL, INFO or NOT RUN, and the script exits 1 if any check fails. Nothing in it is tied to one account: every path comes from the environment of whoever runs it.

| Check | What it looks at | What to do when it fails or warns |
|---|---|---|
| `studio-version` | The installed Studio build against Roblox's latest for Windows (one request to Roblox's public version service; `-Offline` skips it) | Close Studio and open it again: it updates when it starts. Then open it once more (see `mcp-tools`) |
| `unquoted-path` | A file at `C:\Users\First` when your user folder is `C:\Users\First Last` (step 5 under Windows) | Run the script again with `-Fix`: it renames the file to `<name>.txt`, and when the file is Administrators', as in `C:\Users`, through one elevated PowerShell that Windows asks you to allow. Nothing is deleted |
| `studio-installer` | Studio's last update attempt, in `%LOCALAPPDATA%\Roblox\logs` | Error 193 is `unquoted-path`. If a failed update is still marked in progress, Studio may skip its update at start: run `RobloxStudioInstaller.exe` from the folder of `RobloxStudioBeta.exe` |
| `mcp-launcher` | Which `StudioMCP.exe` BetterStudio starts: the one `%LOCALAPPDATA%\Roblox\mcp.bat` names (through `cmd.exe`, as the adapter does), or `BETTERSTUDIO_STUDIO_MCP` | After an update, `mcp.bat` should name the new build's folder |
| `mcp-tools` | Studio's MCP tool list against the tool contract, and which BetterStudio features a difference turns off | Close Studio, open it again and rerun: Studio applies new settings on its next start, and its MCP tools change with them (on 2026-12-20 the first start after an update still listed the old tools). If a current, restarted Studio still differs, save its list with `-SaveToolList <file>` (the form of `adapters/studio/tests/fixtures/tools/`, descriptions hashed) and send it to whoever maintains the contract |

Apart from `-Fix`, it only reads: it asks Studio's MCP server for its tool list without calling any tool, never opens or saves a place, and stops only the server it started.

## Register the MCP server in Claude Code

Claude Code starts `betterstudio mcp` itself, as a local stdio server. Register it once per game folder, from that folder, with Claude Code's documented `claude mcp add` command (source: Claude Code's MCP documentation, `https://code.claude.com/docs/en/mcp`, "Option 3: Add a local stdio server", read on 2026-12-16):

```sh
claude mcp add --transport stdio betterstudio -- betterstudio mcp --project <absolute path to the game folder>
```

- Everything after `--` is the command Claude Code runs, passed untouched, so `--project` reaches `betterstudio`. Give the folder's absolute path, so the server doesn't depend on the folder Claude Code starts it in.
- Without `--scope` the server is added in Claude Code's default **local** scope: only for the folder you ran the command in, stored in your own `~/.claude.json`, not in the repo. Don't use `--scope project` for a real game: it writes `.mcp.json` into the project, with your path in it.
- If `betterstudio` isn't on `PATH`, give its full path instead (for a build, `<repo>/target/debug/betterstudio`). On Windows, rustup doesn't always add `%USERPROFILE%\.cargo\bin` to `PATH` (check with `Get-Command betterstudio`); if it's missing, register `"$env:USERPROFILE\.cargo\bin\betterstudio.exe"`, or add that folder to `PATH` and open a new terminal.
- Add `--read-only` after `mcp` for a server that can only read.

Check it with `claude mcp get betterstudio` (or `claude mcp list`), and inside Claude Code with `/mcp`. Remove it with `claude mcp remove betterstudio`. The server starts the BetterStudio daemon if none is running; the daemon keeps running after Claude Code exits, until `betterstudio daemon stop` (also when `betterstudio mcp` itself started it: seen on Windows on 2026-12-20 with Claude Code 2.1.334; [`sdk/cli/LIVE.md`](../sdk/cli/LIVE.md) step 8 checks it).

**On Windows, start the daemon yourself before an unattended run whose output goes through a pipe**, from another window: `betterstudio daemon start`. This holds for every client. A daemon that starts inside the run, by the server or by `betterstudio daemon start`, can keep the output of the run's PowerShell or cmd open. Whatever reads that output through a pipe, such as a script, a CI job or another agent, then waits until the daemon stops, long after the agent has finished (seen on 2026-12-20 with Claude Code 2.1.334 in PowerShell). With Git Bash as the run's shell it didn't happen.

## Register the MCP server in Codex

Codex starts `betterstudio mcp` the same way. Put it in the **game's own** Codex configuration, the file `.codex/config.toml` in the game folder (source: Codex's MCP documentation, `https://learn.chatgpt.com/docs/extend/mcp.md?surface=cli`, read on 2026-12-20):

```toml
[mcp_servers.betterstudio]
command = "betterstudio"
args = ["mcp", "--project", '<absolute path to the game folder>']
required = true
startup_timeout_sec = 30
tool_timeout_sec = 300
```

- Keep the single quotes around the path: inside them, a Windows path's backslashes stay as they are.
- Codex reads this file only in a folder you trust; it asks the first time you start it there. The file holds your path, so keep it out of Git.
- `required = true` makes Codex stop with BetterStudio's reason when the server can't start. Without it, Codex waits one second and may begin without BetterStudio's tools.
- The two time limits are what current versions of Codex use by themselves (read in its source at `rust-v0.179.0`). Older ones give a server 10 seconds to start and a call 60 or 120, and the longest BetterStudio answer takes a little over two minutes.
- `codex mcp add betterstudio -- betterstudio mcp --project <absolute path>` works too, but it writes to `~/.codex/config.toml`, which Codex uses in **every** folder: an agent working on something else could then change this game's Studio.
- If `betterstudio` isn't on `PATH`, give its full path, as for Claude Code. Add `"--read-only"` to `args` for a server that can only read.

Check it with `codex mcp list` in the game folder, and inside Codex with `/mcp`. Codex asks you before `scene_change` and `script_change`, and runs the other tools without asking. **That includes `test_run`, which takes over your Studio for a few seconds**, though only in a copy of BetterStudio's fixture place. To be asked before that one too, add `default_tools_approval_mode = "writes"` to the entry.

`codex exec` has nobody to ask, so it refuses what needs a yes. For an unattended run, use **a new empty folder connected to a fixture copy, never a real game's folder**: `script_change` writes the files of whatever folder it runs in. Allow the tool on the command line, for that one run, not in the file, where the permission would stay:

```sh
codex exec -c mcp_servers.betterstudio.tools.script_change.approval_mode=approve "…"
```

BetterStudio's tests start its server as Codex would, but a real Codex hasn't run it yet: [`sdk/cli/LIVE-LOOP.md`](../sdk/cli/LIVE-LOOP.md) is that check.

## Register the MCP server in GitHub Copilot CLI

Put it in the file `.mcp.json` in the game folder (source: Copilot CLI's documentation, `https://docs.github.com/en/copilot/how-tos/copilot-cli/customize-copilot/add-mcp-servers`, and `copilot help permissions` of version 1.0.112, both read on 2026-12-20):

```json
{
  "mcpServers": {
    "betterstudio": {
      "type": "local",
      "command": "betterstudio",
      "args": ["mcp", "--project", "<absolute path to the game folder>"]
    }
  }
}
```

- In JSON, write each backslash of a Windows path twice, or use `/`. The file holds your path, so keep it out of Git. Claude Code reads `.mcp.json` too, and will offer you the same server.
- Copilot CLI reads the file only in a folder you trust. An unattended run (`-p`) in any other folder leaves the server out; `--trust-folder` trusts the folder for that run.
- On **macOS**, add `"env": { "TMPDIR": "${TMPDIR}" }` to the server. Copilot CLI passes a server only `PATH` and a few other variables, and BetterStudio finds its daemon through `TMPDIR`: without it, a second daemon would start that your terminal's `betterstudio daemon status` doesn't show.
- `copilot mcp add betterstudio -- betterstudio mcp --project <absolute path>` writes to `~/.copilot/mcp-config.json` instead, which applies in **every** folder.

Copilot CLI asks before each tool call. For an unattended run, use **a new empty folder connected to a fixture copy, never a real game's folder**, and allow the tools that run needs by name. All of this lasts for that run only:

```sh
copilot -p "…" --trust-folder --allow-tool='betterstudio(project)' --allow-tool='betterstudio(script_change)' --allow-tool='betterstudio(test_run)' --allow-tool='betterstudio(describe_operation)'
```

`--allow-tool=betterstudio` alone would allow `scene_change` as well. A real Copilot CLI session hasn't run BetterStudio yet either.

## Any other agent

**One that supports MCP** can use the same server if it starts local (stdio) servers: the command `betterstudio`, with the arguments `mcp`, `--project` and the game folder's absolute path. The server needs `PATH`, and `LOCALAPPDATA` on Windows or `TMPDIR` on macOS; some clients pass on only the variables you name. If the client limits how long a server may take to start, or one call, give it at least 15 and 150 seconds.

**One that only has a terminal** uses the CLI. Paste this into the game's `AGENTS.md`:

```markdown
## Roblox Studio

Read, change and test this game's Studio place with the `betterstudio` command, and nothing else. `--json` prints one JSON object. Put an operation's input in a UTF-8 file and pass it with `--input "@input.json"`.

- What it can do: `betterstudio op list`; `betterstudio op describe <operation>` shows one operation's input and output.
- Read a script: `betterstudio op run sync.read_script --json --input "@input.json"`, with `path` in the input. Keep `output.file.revision`.
- Change it: `betterstudio op run sync.write_script --write --json --expected-revision <that revision> --input "@input.json"`, with `path` and the whole new text as `content`. Studio runs it once the state is `integrated`.
- Test it, only in a copy of BetterStudio's fixture place: `betterstudio op run studio.run_tests --write --json`.
- Exit codes: **0** done. **9** the tests didn't pass: some failed, or none ran. **6** someone changed it since you read it: run the read that `errors[0].details.next` names, then decide again. **4** partly done, or unknown: read before you try again; if the message names a read, run that one. **2** your request is wrong: the message says how. **3** no daemon runs: `betterstudio daemon start`. **5** not allowed: ask the person. **7** Studio can't do it now: it is closed, its tools changed, or a playtest is running or was stopped. Read the message, and ask the person when it needs them. **1** something else went wrong, such as tests that ran out of time: read the message.
- Only the person picks a Studio, with `betterstudio connect`. Never pick one yourself.
```

An agent whose shell runs in a sandbox may not reach BetterStudio's daemon from it. Its MCP server runs outside the sandbox, so use that where the agent has MCP.

## Set up script sync

BetterStudio changes a script by writing its file in your project folder; a sync tool that **you** install and run carries the file into Studio. BetterStudio never installs, starts or stops Rojo or Script Sync, never writes a script's text into Studio itself, and never saves or publishes the place ([decision 0009](decisions/0009-script-sync.md)). It reads the mapping in this order: `.betterstudio/sync.json`, then a Rojo `default.project.json` in the project folder, otherwise no tool.

**Roblox Studio's Script Sync.** Script Sync keeps its mapping inside the place, where BetterStudio can't read it, so declare it once per clone:

1. In Studio's Explorer, right-click the instance to sync (a service such as `ServerScriptService` works), choose **Script Sync > Sync to…**, and pick a folder inside the game folder with **Save to Folder**, for example `scripts/`.
2. Script Sync creates a folder named after the instance **inside** the folder you picked (`scripts/ServerScriptService/`). That inner folder is the one to map:

   ```sh
   betterstudio sync map scripts/ServerScriptService ServerScriptService
   ```

   It shows what it will write and asks first; `--yes` skips the question (and is needed with `--json` or without a terminal). It writes only `.betterstudio/sync.json`, which Git ignores, and warns when the folder's last part isn't the instance's name, which usually means you mapped the folder you picked instead of the one Script Sync created. Run it again with the same folder to change its Studio path.

**Rojo.** A Rojo project needs no `sync map`: BetterStudio reads `default.project.json` in the game folder as it is. Run `rojo serve` and connect Rojo's Studio plugin yourself.

Then `betterstudio sync status` lists each mapped script file, and `betterstudio op run sync.check` compares them with the open place. The states BetterStudio reports, from least to most (it never says `verified` for a script):

| State | Meaning |
|---|---|
| `written` | The file on disk changed; Studio doesn't hold the text yet (`not_synced_yet`). Is the sync tool running? |
| `synced` | Studio's script holds the file's text, but it won't run as mapped: `disabled`, `wrong_class` or `wrong_run_context` says why |
| `integrated` | Studio's script holds the file's text and is the class, run context and enabled state the mapping says |
| `studio_differs` | Studio holds other text, such as an edit a person made in Studio; BetterStudio's writes to that file stop with `stale_revision` until the two agree, or until a write names the Studio text it chose to replace (below) |
| `missing_in_studio` | The mapping names a script Studio doesn't have |
| `unmapped` | A Luau file the mapping doesn't place |
| `not_checked` | Studio wasn't read (no Studio chosen, or it couldn't be reached); revisions and Git state are still reported |

Through `betterstudio mcp`, `sync.check` and `sync.read_script` are in the `project` tool and `sync.write_script` (version 2) is the `script_change` tool; with the CLI, run `betterstudio op run sync.write_script --write …` (`op run` speaks the newest version the daemon lists unless you pass `--version`). A write waits for the sync tool (10 seconds by default, at most 30); if the tool doesn't deliver in time, the result is `partially_applied` (the file stays written) and the CLI exits 4. Take a change back with Git, or with Studio's own undo for what the sync tool applied.

When a write stops with `stale_revision`, its error's `details` is a conflict report ([decision 0010](decisions/0010-conflict-and-reconnect.md) rules 1–5; schema `sdk/schemas/conflict-report.schema.json`): `reason` says why (`studio_differs`, `studio_has_script` or `file_changed` for a script), and `next` names the read that settles it, here `sync.read_script` with the file's path. `sync.read_script` shows both sides: the file's text and revision, Studio's text and its text revision (`studio:sha256:…`). To keep the person's Studio edit, write Studio's text to the file; to keep yours, or a merge, write that. Either way pass the file's revision as `expected_revision` and Studio's as `expected_studio_revision`: the write goes ahead only while neither side has moved since that read. BetterStudio never merges text and never writes a script's source into Studio itself.

## When a change conflicts or a connection breaks

BetterStudio never applies a change twice and never guesses whether one landed ([decision 0010](decisions/0010-conflict-and-reconnect.md)). What you or an agent sees, and what to run:

| What happened | What you see | Exit | What to run |
|---|---|---|---|
| Someone changed the instance or file since you read it (a person in Studio, another agent, a daemon restart) | `failed`, `stale_revision`; `details` is a conflict report: `reason` (`values_changed`, `revision_moved`, `no_baseline`, `daemon_restarted`, `in_doubt`, `instance_replaced`, `studio_differs`, `studio_has_script`, `file_changed`), what was expected and what is there now, and `next` | **6** | The read in `next` (the CLI's summary prints it as a command: `studio.read` for an instance, `sync.read_script` for a script), then write again with the revision it gives |
| Studio's MCP server stopped or hung during a property write | The write reconnects and reads the instance back once, on its own: `verified` if the value is there, otherwise `unknown` with `details.recovery` saying why, and the instance **in doubt** | **4** | `betterstudio op run studio.read` of the instance: the read says whether the write `landed`, `not_landed` or was `changed_by_someone_else`, and clears the doubt. A write to an instance in doubt is refused until then |
| The connection to the daemon broke after a change was sent (the CLI) | `not_connected`: the outcome is unknown, the change was not sent again, and the message names the read with your request's own input | **4** | The command it names: `betterstudio op run studio.read --input '{"studio_id":…,"path":…}'` for a property write, `betterstudio op run sync.check --input '{"paths":[…]}'` for a script write, `betterstudio op run studio.probe --input '{"studio_id":…}'` after a test run (its `mode` is `Play` while the playtest is still going: press Stop in Studio) |
| The same, through `betterstudio mcp` | If the same daemon still runs, the server asks it for the change's result by its idempotency key and returns that result. If the daemon restarted, the change is never sent again: `not_connected`, outcome unknown, with a read of what is there now in `details.readback` | — | Read back (`scene_read`, or `project`'s `sync.check`) before trying the change again. After `test_run`, the attached read is a `studio.probe`, which shows whether the playtest is still going |
| BetterStudio couldn't confirm that a playtest it started has stopped | `playtest` is `left_running`, with a warning; the next test run is refused (`playtest_running`) and says so again | as the tests came out | Press Stop in Studio |
| A Studio closed or reopened (a new `studio_id`) while a write was in doubt | The write moves to the **lost** list: nobody can tell whether it landed | 4 or 7 | Check the place by hand; `betterstudio connect` to choose the reopened place |

**A property write checks each property, not the whole instance** ([decision 0011](decisions/0011-property-level-conflicts.md)). `studio.set_properties` (version 2) given an `expected_revision` older than the instance's current one looks at what changed since: if someone changed a property the write sets, it stops with `stale_revision`, `reason` `revision_moved`, `cause` `properties_changed`, and the report's `properties` gives each such property with `baseline` (its value at your revision) and `live` (its value now), and `other_changed` names the other properties that changed; the CLI's summary prints both lists. If only other properties changed, the write goes ahead on the current revision, says so in `output.rebased_from`, and names those properties in a warning; an edit nobody had read yet is found by the write's own check before sending and named the same way. Pass `"conflict_scope": "instance"` in the input to stop on any change to the instance instead (`cause` `revision_mismatch`). A revision too old for the daemon to compare (it keeps the last 16 per instance, this daemon run only) is `cause` `history_gone`: read again. `studio.read` (version 2) lists what changed since you last read or edited the instance in the same session in `changed_properties`, each property with its value `before` and `after` (each CLI command is a session of its own). Give it `since_revision` to compare with a revision you choose instead, and it answers `since_revision_unknown: true` (not an error) when that revision is gone. A value longer than 1 KiB appears in both as `{"sha256", "bytes"}`, never in full. Two writes to the **same** property that start from the same revision are never merged: the second is always a conflict.

`betterstudio sync status` lists what BetterStudio isn't sure about: instances **in doubt** (with the `studio.read` that settles each) and **lost** writes. Both cover the running daemon only: after `betterstudio daemon stop` or a crash both lists are empty, a revision from before the restart is refused as `daemon_restarted`, and the place should be read again.

**Evidence survives a restart** ([decision 0012](decisions/0012-evidence-store.md)). Every change leaves a record in the project's `.betterstudio/evidence.db`. A change the daemon never finished or couldn't record becomes an `inconclusive` one, and `sync status` says how many changes were never confirmed; `betterstudio evidence list --result inconclusive` shows them. To see whether an earlier change still holds, run `betterstudio evidence inspect --id <ID>` with an ID from the change's result or from `betterstudio evidence list`. It looks at the file and Studio again and answers current, stale or unconfirmed.

## Several agents at once

Several agents can work on one open Studio through one daemon ([decision 0014](decisions/0014-several-agents-at-once.md)). Each `betterstudio mcp` counts as one agent, for as long as its connection to the daemon lives, and so does each single CLI command.

| What the agents do | What happens |
|---|---|
| Read | Reads run side by side. None waits for another agent, or for an edit. Only a test run in the same Studio holds them up (last row) |
| Edit one Studio | One edit at a time, in the order they came. An edit waits at most 20 seconds for its turn. If it doesn't come, the edit fails with `timeout`, `details.reason` `edit_turn` (exit 1): nothing was sent, so send it again. One that waited a second or more says so in a warning. `studio.probe` with a `studio_id`, which `betterstudio connect` runs too, takes a turn to read that Studio's build and place name: it waits at most 10 seconds, then reports the rest without them |
| Set the **same** property | One lands. The other stops with `stale_revision` (exit 6) and names the property, what that agent last saw and what is there now, even if it passed no `expected_revision`: BetterStudio remembers which revision it last gave each agent |
| Set **different** properties of one instance | Both land. The second agent gets a warning naming what the first one changed |
| Write the **same** script file | One lands. The other stops with `stale_revision`, `file_changed` (exit 6): a write to an existing file must name the revision it read, and that isn't the file's any more. Writes to different files don't wait for each other. A write that can't start within 10 seconds, because others to its file are running, fails with `timeout`, `details.reason` `file_turn` (exit 1), and nothing is written: send it again. One whose file is changed again before Studio got its text says so: `partially_applied` with `file_changed` (exit 4) |
| Run the tests (`studio.run_tests`, in a fixture copy) | The run waits its turn like an edit, at most about 17 seconds, and then up to 5 seconds for calls to that Studio that are still out. Then it has that Studio to itself: every other agent's call to it waits until the playtest is over, which usually takes a few seconds. A call that can't wait that long fails with `timeout`, `details.reason` `deadline`, and a script write with `studio_busy`. Nothing was sent or written, so send it again. Two agents' runs go one after the other |

Four things to know:

- **Agents that share one `betterstudio mcp` count as one**, such as the subagents of one Claude Code session. Tell each to pass the revision from its own read as `expected_revision`, so that they notice each other's edits too.
- **A CLI command remembers nothing from the one before.** Pass `--expected-revision` with the revision your last read printed.
- **Reading some of an instance's properties counts as reading them all.** An agent that asked only for `Transparency` isn't stopped from replacing a `Material` that somebody set before that read. Let it read what it is about to set.
- **If a server's connection to the daemon breaks**, it opens a new one by itself, but what its agent had read no longer counts. An edit that names no revision then stops with `stale_revision`, `no_baseline`, until the agent has read the instance again. That read says `since_revision_unknown`: BetterStudio can't tell what changed meanwhile.

**Agents that want different versions of the same thing need separate copies.** BetterStudio never merges two versions. Give each agent:

1. its own Git worktree of the game: `git worktree add ../my-game-b -b idea-b`;
2. its own copy of the place, saved under another file name (so you can tell the windows apart) and open in its own Studio window;
3. its own choice of Studio: run `betterstudio connect --init` in the worktree and pick that window. Git ignores `.betterstudio/`, so the worktrees don't share it;
4. its own script sync. A copied place still syncs with the first worktree's folder. With Script Sync, stop that sync in the copy, sync it to the new worktree's folder instead, and run `betterstudio sync map` in that worktree. With Rojo, run `rojo serve` in the worktree on a port of its own (`--port`) and connect the copy to that;
5. its own MCP server: register `betterstudio mcp --project <absolute path to the worktree>` for that agent.

Keep the version you like, and bring its scripts back with Git.
