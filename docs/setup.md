# Setting up a machine

What a Windows or macOS machine needs to build and test BetterStudio's Rust workspace. The toolchain choices come from [decision 0003](decisions/0003-core-service-stack.md); the commands you then run are in [`AGENTS.md`](../AGENTS.md), "Verify your work".

## Windows

1. **Visual Studio Build Tools** with the MSVC x64/x86 build tools and a Windows 11 SDK. On Tay's machine (Windows 10) the 2026 Build Tools installer from `https://aka.ms/vs/stable/vs_buildtools.exe` ran with
   `--add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --add Microsoft.VisualStudio.Component.Windows11SDK.28000`
   and installed MSVC 14.52 and SDK 10.0.28000 in about 23 minutes. rustup's guide says Build Tools requires that you already have a license to the Community, Professional or Enterprise edition of Visual Studio; check that those terms fit you.
2. **rustup** from [rustup.rs](https://rustup.rs), with the default host `x86_64-pc-windows-msvc`. If you installed it with another host, run `rustup set default-host x86_64-pc-windows-msvc`. If `cargo` isn't found afterwards, add `%USERPROFILE%\.cargo\bin` to `PATH`.
3. **Don't use the GNU toolchain** (`x86_64-pc-windows-gnu`). Current Windows crates need a GNU assembler it doesn't ship, and the workaround with LLVM's `dlltool` produced a program that crashed before `main`. The details are in [`spikes/stack-0.4/evidence/toolchain-notes.md`](../spikes/stack-0.4/evidence/toolchain-notes.md). BetterStudio's crates stop a GNU build with an error that points to this page.
4. **Long paths.** Some repo paths get deep. Clone with `git -c core.longpaths=true clone https://github.com/rbrusilovski/BetterStudio.git`, run `git config core.longpaths true` inside the clone, and keep the clone on a short path.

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

Then set up a game folder with `betterstudio connect` in it (it asks before writing `.betterstudio/` and asks which Studio to use).

## Register the MCP server in Claude Code

Claude Code starts `betterstudio mcp` itself, as a local stdio server. Register it once per game folder, from that folder, with Claude Code's documented `claude mcp add` command (source: Claude Code's MCP documentation, `https://code.claude.com/docs/en/mcp`, "Option 3: Add a local stdio server", read on 2026-12-16):

```sh
claude mcp add --transport stdio betterstudio -- betterstudio mcp --project <absolute path to the game folder>
```

- Everything after `--` is the command Claude Code runs, passed untouched, so `--project` reaches `betterstudio`. Give the folder's absolute path, so the server doesn't depend on the folder Claude Code starts it in.
- Without `--scope` the server is added in Claude Code's default **local** scope: only for the folder you ran the command in, stored in your own `~/.claude.json`, not in the repo. Don't use `--scope project` for a real game: it writes `.mcp.json` into the project, with your path in it.
- If `betterstudio` isn't on `PATH`, give its full path instead (for a build, `<repo>/target/debug/betterstudio`). On Windows, rustup doesn't always add `%USERPROFILE%\.cargo\bin` to `PATH` (check with `Get-Command betterstudio`); if it's missing, register `"$env:USERPROFILE\.cargo\bin\betterstudio.exe"`, or add that folder to `PATH` and open a new terminal.
- Add `--read-only` after `mcp` for a server that can only read.

Check it with `claude mcp get betterstudio` (or `claude mcp list`), and inside Claude Code with `/mcp`. Remove it with `claude mcp remove betterstudio`. The server starts the BetterStudio daemon if none is running; the daemon keeps running after Claude Code exits, until `betterstudio daemon stop` (not yet verified on Windows when `betterstudio mcp` itself started the daemon: [`sdk/cli/LIVE.md`](../sdk/cli/LIVE.md) step 8 checks it).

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
| The connection to the daemon broke after a change was sent (the CLI) | `not_connected`: the outcome is unknown, the change was not sent again, and the message names the read with your request's own input | **4** | The command it names: `betterstudio op run studio.read --input '{"studio_id":…,"path":…}'` for a property write, `betterstudio op run sync.check --input '{"paths":[…]}'` for a script write |
| The same, through `betterstudio mcp` | If the same daemon still runs, the server asks it for the change's result by its idempotency key and returns that result. If the daemon restarted, the change is never sent again: `not_connected`, outcome unknown, with a read of what is there now in `details.readback` | — | Read back (`scene_read`, or `project`'s `sync.check`) before trying the change again |
| A Studio closed or reopened (a new `studio_id`) while a write was in doubt | The write moves to the **lost** list: nobody can tell whether it landed | 4 or 7 | Check the place by hand; `betterstudio connect` to choose the reopened place |

**A property write checks each property, not the whole instance** ([decision 0011](decisions/0011-property-level-conflicts.md)). `studio.set_properties` (version 2) given an `expected_revision` older than the instance's current one looks at what changed since: if someone changed a property the write sets, it stops with `stale_revision`, `reason` `revision_moved`, `cause` `properties_changed`, and the report's `properties` gives each such property with `baseline` (its value at your revision) and `live` (its value now), and `other_changed` names the other properties that changed; the CLI's summary prints both lists. If only other properties changed, the write goes ahead on the current revision, says so in `output.rebased_from`, and names those properties in a warning; an edit nobody had read yet is found by the write's own check before sending and named the same way. Pass `"conflict_scope": "instance"` in the input to stop on any change to the instance instead (`cause` `revision_mismatch`). A revision too old for the daemon to compare (it keeps the last 16 per instance, this daemon run only) is `cause` `history_gone`: read again. `studio.read` (version 2) lists what changed since you last read or edited the instance in the same session in `changed_properties`, each property with its value `before` and `after` (each CLI command is a session of its own). Give it `since_revision` to compare with a revision you choose instead, and it answers `since_revision_unknown: true` (not an error) when that revision is gone. A value longer than 1 KiB appears in both as `{"sha256", "bytes"}`, never in full. Two writes to the **same** property that start from the same revision are never merged: the second is always a conflict.

`betterstudio sync status` lists what BetterStudio isn't sure about: instances **in doubt** (with the `studio.read` that settles each) and **lost** writes. Both cover the running daemon only: BetterStudio keeps nothing on disk, so after `betterstudio daemon stop` or a crash nothing from before is known, a revision from before the restart is refused as `daemon_restarted`, and the place should be read again.

## Several agents at once

Several agents can work on one open Studio through one daemon ([decision 0014](decisions/0014-several-agents-at-once.md)). Each `betterstudio mcp` counts as one agent, for as long as its connection to the daemon lives, and so does each single CLI command.

| What the agents do | What happens |
|---|---|
| Read | Reads run side by side. None waits for another agent, or for an edit |
| Edit one Studio | One edit at a time, in the order they came. An edit waits at most 20 seconds for its turn. If it doesn't come, the edit fails with `timeout`, `details.reason` `edit_turn` (exit 1): nothing was sent, so send it again. One that waited a second or more says so in a warning. `studio.probe` with a `studio_id`, which `betterstudio connect` runs too, takes a turn to read that Studio's build and place name: it waits at most 10 seconds, then reports the rest without them |
| Set the **same** property | One lands. The other stops with `stale_revision` (exit 6) and names the property, what that agent last saw and what is there now, even if it passed no `expected_revision`: BetterStudio remembers which revision it last gave each agent |
| Set **different** properties of one instance | Both land. The second agent gets a warning naming what the first one changed |
| Write the **same** script file | One lands. The other stops with `stale_revision`, `file_changed` (exit 6): a write to an existing file must name the revision it read, and that isn't the file's any more. Writes to different files don't wait for each other. A write that can't start within 10 seconds, because others to its file are running, fails with `timeout`, `details.reason` `file_turn` (exit 1), and nothing is written: send it again. One whose file is changed again before Studio got its text says so: `partially_applied` with `file_changed` (exit 4) |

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
