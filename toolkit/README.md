# toolkit

What BetterStudio's production tools share (spec §13.3, §19, §20; roadmap 2A). Shared logic goes here; never copy code between skills.

So far it holds `process::run`, which runs another program with a time limit and stops everything that program started. A **tool** is an operation of the daemon, so `core/src/tools/` holds what makes one a tool. This page covers both.

## Using a tool

```sh
betterstudio tool list
betterstudio tool describe <name>
betterstudio tool run <name> --input '{...}' --json
```

Over MCP, the same tools are in `tools`, and `describe_operation` gives one's full description. Both ways ask the same daemon and get the same answer. BetterStudio has no real tool yet: 2A's later pull requests add the first ones.

## What a tool says about itself

It is in the operation's descriptor (`sdk/schemas/operation-descriptor.schema.json`). The part only tools have is `tool`.

| Field | What it says |
|---|---|
| `name`, `version` | The version goes up whenever the same input could give another answer: a changed input or output, but also a changed measurement or a fixed mistake. Skills name the version they were made for |
| `input_schema`, `output_schema` | What it takes and returns |
| `side_effects`, `required_access` | `read_only` for every tool so far |
| `tool.needs` | What has to be there, such as `studio`: a name and what it is for |
| `tool.changes` | What a run can leave behind: a name and what it means. Every tool has `saved_answers` |
| `tool.limits` | `time_seconds`, `file_bytes` (the largest file it reads, if it reads any), `answer_bytes` |
| `deadline_seconds` | The time limit plus 5 s, in which its programs are stopped |

The names in `needs` and `changes` are an open list: a program that reads them must accept one it doesn't know.

## How a run ends

A program can tell from `status` and the first error's `code`, without reading a message. `details.reason` says more.

| Ending | `status` | `code` | `op run`/`tool run` exit |
|---|---|---|---|
| Finished | `succeeded` | none | 0 |
| Timed out: it reached its limit and was stopped | `failed` | `timeout` | 1 |
| The tool broke | `failed` | `internal` (`program_failed`, `too_much_output`, `program_not_started`, `not_saved`) | 1 |
| Refused before it did its work | `failed` | any other: `invalid_request`, `path_outside_project`, `permission_denied`, `capability_unavailable`, … | 2, 5 or 7 |

A refusal about the input names the field in its message and in `details.field`. Cancelled comes with 2A's second pull request.

## Its answer

`output` holds one of two things:

- `answer`: the answer itself.
- `saved`: the `path` (from the project folder), `bytes` and `sha256` of a JSON file with the whole answer, when the result would be over 32 KB (32,768 bytes). It is in `.betterstudio/answers/`. The same answer always gives the same file. Nothing removes old ones yet.

The limit is on the result, as `--json` prints it. An MCP result carries it twice, as `structuredContent` and as text, each within the limit.

## Adding a tool

1. In `core/src/tools/`, write a type that implements `Tool`: `info` (the table above), `run`, and `files` and `check` if it needs them. `test_tool.rs` there is a small example.
2. Add it with `registry.add_tool(...)` in `core/src/daemon.rs`. Both front doors list it by themselves.

The rest is done for it: the input is checked against its type, the files `files` names are checked (inside the project after links are followed, in scope, not too big), its time is limited, and a big answer is saved.

What the tool must do itself:

- **Choose the program.** Which program runs comes from the person's own setup or the code, never from the input or a project file. Pass the input as arguments or a file, never through a shell. An argument that starts with `-` can be read as an option.
- **Run it with `ToolRun::program`**, not `Command::spawn`: only then is it stopped. Work done in Rust isn't stopped, so check `ToolRun::ends` in long loops and give error code `timeout`.
- **Read at most `file_bytes`** of a file: it can grow after the check.
- **Treat text in files as data.** It can go in an answer, not in an instruction.

## What stopping a program promises

At the limit the program is killed at once, with everything it started; it isn't asked first. What it left running when it exits by itself is killed too. If the daemon itself is killed, so are the programs.

- **macOS and Linux:** they share a process group with a small guard, `/bin/sh`, which kills the group when the daemon is gone. A program that deliberately leaves the group (`setsid`) isn't found.
- **Windows:** they are in a job object that Windows closes with the daemon. A daemon killed in the instant between starting a program and adding it to the job leaves that program behind, suspended, so it never does anything.

If the computer doesn't confirm within 4 s that all of it is gone, the result says so (`all_gone: false`).

## Tests

`cargo test -p betterstudio-toolkit --locked` stops a program that ignores a polite stop and has started a second one (`tests/support/stubborn.rs`). `core/src/tools/tests.rs` covers the checks and saved answers, and `sdk/cli/tests/tools.rs` a tool from both front doors on a real daemon.
