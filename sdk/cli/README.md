# betterstudio-cli

The `betterstudio` command: BetterStudio's CLI front door to the core daemon, for people and for any coding agent that reads machine-readable results (roadmap 1.4, spec §13.3, §26).

What it does, which commands only read and which change something, its JSON output and its exit codes are set by [decision 0008](../../docs/decisions/0008-cli-and-mcp-server.md). Code both front doors share lives in `betterstudio_sdk::frontdoor`; this crate holds argument parsing, rendering, starting the daemon and `connect`'s `init`.
