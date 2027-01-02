# Where everything is

Read only what your stage prompt points to. Only the boss edits this file and `docs/build/`.

| Path | What it holds | When to read it |
| --- | --- | --- |
| `AGENTS.md` | Rules for every agent, tests, hard boundaries | Always |
| `CLAUDE.md` | How to run, which tests when, builder rules | Always in Claude Code |
| `docs/build/spec/build-spec.md` | The spec, the source of truth (112 KB) | Only the sections your prompt names |
| `docs/build/STAGES.md` | The boss's board: settings, order, traps for later stages | Boss, Rik and Tay |
| `docs/build/boss-prompt.md` | How the boss runs the build | Boss, Rik and Tay |
| `roadmap/ROADMAP.md` | Every stage ID, and what unlocks a phase | When you need an ID |
| `roadmap/phases/` | Each stage's result, "Done when", limits and needs | Your stage's entry |
| `docs/decisions/` | What was decided and why, and how real Studio behaves | The ones your prompt names |
| `sdk/schemas/` | The shared formats, generated from Rust | When you touch a request or a result |
| `docs/survey/` | What we measured or looked up before building | When a decision points there |
| `docs/setup.md` | Setting up a Windows or macOS machine | When something won't build or run |
| `fixtures/` | The test place, Blender files and models for tests | When a test needs an asset |
| `roadmap/plans/` | How Phases 0 and 1 were built, with evidence | Only when a link leads there |

Stage prompts go in `docs/build/stages/<id>-<slug>/prompt.md`, from 3A on. Read only your own.

Status is in the [progress sheet](https://docs.google.com/spreadsheets/d/1l3vC3fzGQ8yTNv7I6H_Fz1G2FC3Sd-_C2ZJ96Js2KHk/edit), not in the repo.

Shared formats are settled in these decisions: requests and results in `0005`, the service and its channel in `0006`, script sync in `0009`, conflicts in `0010`, evidence in `0012`, skill packages in `0019`, the Blender sandbox in `0020`.

Each code folder has a `README.md` or `LIVE.md` where it needs one. `LIVE.md` files are the steps to check in real Studio.
