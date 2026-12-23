# sdk/schemas

JSON Schema files generated from the Rust types registered in `betterstudio_sdk::schemas`. Do not edit them by hand.

| File | Type | What it describes |
|---|---|---|
| `request-envelope.schema.json` | `betterstudio_protocol::Request` | An operation request, as BetterStudio accepts it |
| `result-envelope.schema.json` | `betterstudio_protocol::OperationResult` | An operation result, as BetterStudio writes it |
| `project-file.schema.json` | `betterstudio_protocol::ProjectFile` | The project identity file, `.betterstudio/project.json`, as BetterStudio accepts it ([decision 0006](../../docs/decisions/0006-core-daemon-and-channel.md) rule 6) |
| `operation-descriptor.schema.json` | `betterstudio_protocol::OperationDescriptor` | One operation as the daemon's registry lists it: side effects, access, duration, cost and its input and output schemas ([decision 0006](../../docs/decisions/0006-core-daemon-and-channel.md) rule 9) |
| `channel-hello.schema.json` | `betterstudio_protocol::channel::Hello` | The first frame a client sends on the daemon's channel: protocol version, client, project folder, access and scope ([decision 0006](../../docs/decisions/0006-core-daemon-and-channel.md) rule 4) |
| `channel-control-hello.schema.json` | `betterstudio_protocol::channel::ControlHello` | The first frame of a control connection instead: protocol version and client, no project. A control connection may run only `daemon.*` operations; only the CLI opens one, never the MCP server ([decision 0006](../../docs/decisions/0006-core-daemon-and-channel.md) rules 4 and 8) |
| `channel-cancel.schema.json` | `betterstudio_protocol::channel::Cancel` | The frame that cancels the tool run a connection is waiting for ([decision 0017](../../docs/decisions/0017-cancelling-a-tool.md) rule 1) |
| `channel-welcome.schema.json` | `betterstudio_protocol::channel::HelloReply` | The daemon's answer to a first frame: a `welcome` with the new session, a `control_welcome` with the control connection's ID (no project, no session), or `refused` with a 0005 error ([decision 0006](../../docs/decisions/0006-core-daemon-and-channel.md) rule 4) |
| `studio-choice.schema.json` | `betterstudio_protocol::StudioChoice` | The remembered Studio, `.betterstudio/studio.json`, as BetterStudio accepts it: written by `betterstudio connect`, read by both front doors to fill `studio_id` ([decision 0008](../../docs/decisions/0008-cli-and-mcp-server.md) rule 8) |
| `sync-mapping.schema.json` | `betterstudio_protocol::SyncFile` | The declared sync mapping, `.betterstudio/sync.json`, as BetterStudio accepts it: the tool and, for Script Sync, which folders map to which Studio instances; written by `betterstudio sync map`, read by the filesystem adapter ([decision 0009](../../docs/decisions/0009-script-sync.md) rule 3) |
| `operation-list.schema.json` | `betterstudio_protocol::OperationList` | `daemon.operations`' output, and what `betterstudio op list --json` prints: every operation's descriptor ([decision 0008](../../docs/decisions/0008-cli-and-mcp-server.md) rule 11) |
| `doctor-report.schema.json` | `betterstudio_sdk::frontdoor::reports::DoctorReport` | What `betterstudio doctor --json` prints: each check's state and next step, and each operation's readiness ([decision 0008](../../docs/decisions/0008-cli-and-mcp-server.md) rule 9) |
| `connect-report.schema.json` | `betterstudio_sdk::frontdoor::reports::ConnectReport` | What `betterstudio connect --json` prints: whether it initialised, the Studios listed, the one chosen and its operations' readiness ([decision 0008](../../docs/decisions/0008-cli-and-mcp-server.md) rule 8) |
| `daemon-report.schema.json` | `betterstudio_sdk::frontdoor::reports::DaemonReport` | What `betterstudio daemon start`, `stop` and `status` print with `--json` ([decision 0008](../../docs/decisions/0008-cli-and-mcp-server.md) rule 5) |
| `sync-map-report.schema.json` | `betterstudio_sdk::frontdoor::reports::SyncMapReport` | What `betterstudio sync map --json` prints: the folder added or replaced, the whole mapping written and any warnings ([decision 0009](../../docs/decisions/0009-script-sync.md) rule 13) |
| `skill-check-report.schema.json` | `betterstudio_sdk::frontdoor::reports::SkillCheckReport` | What `betterstudio skills check --json` prints for a good package: its ID, version and checksum, each part's tokens and any notes ([decision 0019](../../docs/decisions/0019-skill-package-and-lock.md)) |
| `conflict-report.schema.json` | `betterstudio_protocol::ConflictReport` | The `details` of every `stale_revision` error: what conflicted, why (one of nine reasons), the expected and current revisions, the written properties' baseline and live values or the script's Studio text revision (never any text), and `next`, the read-only operation that settles it ([decision 0010](../../docs/decisions/0010-conflict-and-reconnect.md) rules 1–5) |
| `front-door-error.schema.json` | `betterstudio_sdk::frontdoor::reports::ErrorReport` | What a `betterstudio` command prints with `--json` when it fails before it has anything else to print, such as a usage error or a daemon that isn't running ([decision 0008](../../docs/decisions/0008-cli-and-mcp-server.md) rule 5) |

The types live in [`sdk/protocol/`](../protocol/), with valid and invalid example envelopes in [`sdk/protocol/examples/`](../protocol/examples/). [Decision 0005](../../docs/decisions/0005-operation-envelope.md) explains every field, and lists the rules these files can't check, which need the Rust `validate()`.

Only `gen-schemas` writes here, and it deletes any other `*.schema.json` it finds. Schemas captured from elsewhere, such as the snapshot of Roblox's tool schemas that decision 0001 rule 3 checks against, belong under `adapters/studio/`.

File names are `<lowercase-kebab-case>.schema.json`, and `gen-schemas` refuses any other. The drift check compares files byte for byte, so they must keep LF line endings in every checkout. The repo's `.gitattributes` (`* text=auto eol=lf`) does that on every OS, so keep that line.

After changing a type in the schema registry, run `cargo run -p betterstudio-sdk --bin gen-schemas` and commit this folder. `cargo test` fails while these files are out of date. See [decision 0004](../../docs/decisions/0004-repo-layout-and-conventions.md), rule 4.
