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
| `channel-welcome.schema.json` | `betterstudio_protocol::channel::HelloReply` | The daemon's answer to a first frame: a `welcome` with the new session, a `control_welcome` with the control connection's ID (no project, no session), or `refused` with a 0005 error ([decision 0006](../../docs/decisions/0006-core-daemon-and-channel.md) rule 4) |

The types live in [`sdk/protocol/`](../protocol/), with valid and invalid example envelopes in [`sdk/protocol/examples/`](../protocol/examples/). [Decision 0005](../../docs/decisions/0005-operation-envelope.md) explains every field, and lists the rules these files can't check, which need the Rust `validate()`.

Only `gen-schemas` writes here, and it deletes any other `*.schema.json` it finds. Schemas captured from elsewhere, such as the snapshot of Roblox's tool schemas that decision 0001 rule 3 checks against, belong under `adapters/studio/`.

File names are `<lowercase-kebab-case>.schema.json`, and `gen-schemas` refuses any other. The drift check compares files byte for byte, so they must keep LF line endings in every checkout. The repo's `.gitattributes` (`* text=auto eol=lf`) does that on every OS, so keep that line.

After changing a type in the schema registry, run `cargo run -p betterstudio-sdk --bin gen-schemas` and commit this folder. `cargo test` fails while these files are out of date. See [decision 0004](../../docs/decisions/0004-repo-layout-and-conventions.md), rule 4.
