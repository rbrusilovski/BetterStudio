@AGENTS.md

[`CONTEXT.md`](CONTEXT.md) maps where everything else is. Read only what your stage prompt points to.

## How to run

```sh
cargo run -p betterstudio-cli --bin betterstudio --locked -- --help
```

[`docs/setup.md`](docs/setup.md) sets up a machine, Blender, the Roblox knowledge and the MCP server.

## Which tests to run when

- **targeted**, while you work: `cargo test -p <crate> --locked --test <file> <part of a test's name>`, for example `cargo test -p betterstudio-core --locked --test sync sync_write`
- **fast** (about a minute once built), before each push: `cargo test --workspace --locked --lib --bins`
- **full**, once before you open the PR: the three commands in `AGENTS.md`, "Testing". They include the lint and format checks.

## Builder rules

These add to `AGENTS.md`, which comes first.

- Follow YAGNI: use the simplest solution that works (reuse existing code,
  then the standard library or a native feature, then new code). Never cut
  validation, error handling, security, or tests for branching or money
  logic. Prefer clear over clever; don't compress logic onto one line just
  to shorten it. This is about code, not how polished the product looks or
  feels.
- Test real behavior where the code is used from. Stand in only for what is outside it (Studio, Blender, the network, the clock), never for the code under test.
- A test must fail when the feature breaks. Don't write code for a test's own inputs, copy the code's logic into its test, or swallow an error to get a pass. For a bug fix or a "Must handle" case, write the failing test first.
- Keep tests quick and repeatable: no fixed waits where you can wait for the thing itself, and no live network.
- On Sonnet 5.6, ask an Opus 5.6 (`high`) advisor at most twice per PR, and only when something shared or under "Don't change" is unclear, when an existing test or lint setting would have to change, or when a check still fails after one real fix.
- Use Haiku 5.5 subagents only to find, read out or sort things, never for reasoning, tests or code.
- Don't edit `CONTEXT.md` or anything in `docs/build/` unless the boss gave you that job. Put proposed decisions, shared-format changes and new terms in your PR's text.
- Don't use the superpowers skills, even if they load themselves. The spec wins over any skill.
