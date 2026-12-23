# 2B · The skill format in full

For [decision 0019](../../decisions/0019-skill-package-and-lock.md). The fields, limits and names here are part of it. The measurements are why some of them are what they are.

[`example/`](example/) is a project's side of one skill. It is an illustration: `mesh.inspect` isn't merged yet, and nobody has run this skill.

| In `example/` | What it is |
|---|---|
| `mesh-check/` | The package |
| `mesh-check.sha256` | The list its checksum is made from. Installing keeps one beside the copy |
| `betterstudio.lock.json` | The lock file with that skill |
| `betterstudio.overrides/mesh-check.toml` | The project's own changes |
| `AGENTS-block.md` | The block an agent without skill support finds in the project's `AGENTS.md` |

## `skill.toml`

Every field is required unless it says otherwise. "Tokens" are counted as in 0019 rule 8.

| Field | What it holds |
|---|---|
| `format_version` | `1`. A newer number is refused with "update BetterStudio" |
| `id` | 2 to 40 of `a-z 0-9 -`, starting with a letter. No `--`, no `-` at the end, no Windows device name |
| `version` | Three whole numbers, `1.4.0` |
| `status` | `candidate` (not through its checks), `preview` (coverage incomplete, spec §14) or `stable` (spec §15) |
| `use_when` | When to pick it. The only line shown at the start of a session. At most 40 tokens |
| `not_when`, `description`, `outputs` | When not to, what it does, what it gives. At most 60 tokens each |
| `tags` | Up to 8 lowercase words the search matches |
| `requires`, `optional` | Needs. A required tool's needs must be in `requires` |
| `changes` | What a run may leave behind. Holds at least every change its tools have |
| `conflicts` | IDs of skills that can't be in the same project. One side naming the other is enough |
| `[[tools]]` | `name`, `versions` (each one tested) and `optional`. May be left out |
| `[[skills]]` | `id`, `from` (that version or later), `below` (earlier than that) and `optional`. May be left out |
| `[[parts]]` | `path`, `kind`, `summary` (at most 30 tokens) and `sources` (IDs from `licenses.json`; `[]` says it is all our own) |

`skill.toml` and `licenses.json` aren't listed as parts. Everything else is.

| Kind of part | How many | Most tokens | Counts as |
|---|---|---|---|
| `entry` | one, `SKILL.md` | 1,500 | instructions |
| `workflow` | any | 1,300 | instructions |
| `knowledge`, `example`, `template` | any | 2,500 | the rest |
| `notice`, such as a full MIT text | any | 2,500 | the rest |

The entry page has six headings, from spec §13.4: When to use, When not to use, Before you start, Steps, What to hand back, Done when. It names the parts to read, and when.

## Files

- UTF-8 text ending in `.md`, `.toml`, `.json`, `.csv`, `.txt` or `.luau`. A `.luau` file is an example to read. Nothing runs it.
- A path is at most 80 characters of `a-z 0-9 - _ .` with `/` between folders. No part of it starts or ends with a dot or is a Windows device name. `SKILL.md` is the only name with capitals, so two names can't differ only in them.
- At most 100 files. `skill.toml` and `licenses.json` are at most 64 KB each. Reading stops at the first limit passed.
- Links are refused, not followed. Empty folders are ignored.
- The checksum list has one line for each file, `licenses.json` and `skill.toml` included, sorted by the bytes of the path: SHA-256 in lowercase hex, two spaces, path, line feed. To repeat it on Linux, inside the package:

  ```sh
  find . -type f | sed 's|^\./||' | LC_ALL=C sort | xargs sha256sum | sha256sum
  ```

## `licenses.json`

`format_version` and `sources`. Each source has `id`, `title`, `link`, `license` (its SPDX name), `credit` (the line we owe) and, when the full text is owed, `notice` (the path of that part). A part that names a source without an entry here is refused, and so is an entry no part names. The checker can't tell that a text came from somewhere if nobody says so. The example draws on no outside source. For Roblox's docs an entry would be:

```json
{
  "id": "creator-docs-<page>",
  "title": "<title>",
  "link": "<link>",
  "license": "CC-BY-4.0",
  "credit": "Based on \"<title>\" (<link>) by Roblox Corporation, CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Changed by BetterStudio. Not endorsed by Roblox."
}
```

## `betterstudio.lock.json`

`format_version` and `skills`, by ID in alphabetical order. Each has `version`, `sha256` (the package's checksum), `from` (`betterstudio` or `folder`, for people; nothing trusts it) and, after an update, `previous` with those same three. Unknown fields are refused. It is read again just before it is replaced. If it changed meanwhile, nothing is done.

A skill that is in the lock but not on this computer gives the ID, version and checksum, and says whether to update BetterStudio or ask the person for the folder. A skill another one needs can't be removed. If it is missing anyway, the one that needs it stops and names it.

The person's approvals are in `.betterstudio/approved-skills.json` in their home folder, where 2A keeps the choice of Blender.

## `betterstudio.overrides/<id>.toml`

`format_version`, `skill`, `notes` (optional, at most 300 tokens, fits every version) and `[[replace]]` with `path`, `fits` (SHA-256s of the parts it was written for) and `text` (the same limit as the part). These files come with the project, so they deserve the same trust as its `AGENTS.md`.

## Operations

| Read-only, family `skills` | Changing, family `skills_change` |
|---|---|
| `skills.list`, `skills.inspect`, `skills.use`, `skills.read`, `skills.run`, `skills.report` | `skills.install`, `skills.update`, `skills.rollback`, `skills.remove` |

On the command line they are `betterstudio skills list` and so on. `skills.run` takes `{use, tool, input}` and gives `{use, skill: {id, version}, tool: {name, version, tested}, result}`, also when the tool fails. The command line also has `skills check <folder>` for authors, and `skills index` for the `AGENTS.md` block.

`skills index --write` puts the block in the project's `AGENTS.md`, between the two marker lines in the example. Later changes to the lock refresh it. Only the text between the markers is ever touched. If one is missing or there twice, nothing is written. The lock file decides, and the block only points.

## What we measured

On 2026-12-23, on Linux, with throwaway scripts.

**The start of a session,** from `betterstudio mcp` on pull request 34 (`claude/project-thread-efpgdb`): the `initialize` instructions and the tool list, as compact JSON.

| | Bytes | Tokens by rule 8 | Public tokenizers |
|---|---|---|---|
| Instructions, today | 2,875 | 1,098 | 644 to 686 |
| Seven tools, today | 24,162 | 9,735 | about 5,260 to 5,600 |
| [The sketch](session-start-sketch.json), without skills | 5,163 | 2,386 | |
| The sketch's two skills tools, with no skill listed | 1,280 | 602 | |

By rule 8, 398 tokens are left for the project's skills, about 10 lines like the example's. Past that, only IDs are listed. The sketch shows the size, not the wording. The spec's 1,000 to 2,000 (§13.5) doesn't say how to count: the whole sketch is 1,440 to 1,521 by public tokenizers.

**Counting tokens.** Bytes for each token with `o200k_base`, `cl100k_base` and Anthropic's older public tokenizer, and how the two rules compare with the highest of the three. Below 1 is too low.

| Text | Bytes per token | One per 3 bytes | Rule 8 |
|---|---|---|---|
| Tool list, JSON | 4.3 to 4.6 | 1.44 | 1.74 |
| Our decision records | 3.7 to 3.9 | 1.24 | 1.57 |
| Luau | 3.2 to 3.7 | 1.07 | 1.43 |
| Blender report, JSON | 3.1 to 3.4 | 1.03 | 1.53 |
| Checksums | 1.7 | **0.56** | 1.25 |
| Lists of numbers | 1.7 | **0.57** | 1.70 |
| Chinese | 2.7 to 3.8 | **0.88** | 2.65 |
| Emoji | 1.4 to 1.6 | **0.48** | 1.44 |

The other four (the instructions, the spec, indented schemas, Russian) were 1.25 or more with both. Newer Claude models have a tokenizer nobody can run offline. [One measurement](https://simonwillison.net/2026/Apr/20/claude-token-counts/) found 1.46 times as many tokens for plain text. Rule 8 has about that much room on English text and JSON, just misses it on Luau, and doesn't have it on checksums.

**Sending a page.** An MCP result has two halves, and today both hold the whole output. With the page in one half only, a full entry page with notes and a full workflow came to 3,986 tokens, and two full knowledge parts to 5,998. Sent twice, neither fits. Codex and Claude Code show their model the data half of a success (0013 rule 9). Copilot CLI hasn't been checked, so pull request 5 has to.

## Where this differs from spec §13.4

| Spec | Here |
|---|---|
| `entrypoint` | Always `SKILL.md` |
| `knowledge_index`, `workflow_index` | `[[parts]]` |
| `tool_manifest` | `[[tools]]`: names and versions from the toolkit. A package can't bring a tool |
| `license_manifest` | Always `licenses.json`, the name decision 0002 uses |
| `compatibility_manifest` | `requires`, `[[tools]]` and `[[skills]]` |
| `requires = ["studio.observe"]` | 2A's names, such as `studio` |

Its example needs these changes if 0019 is accepted.
