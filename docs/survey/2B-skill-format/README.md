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

Every field is required unless it says otherwise. "Tokens" are counted as [below](#counting-tokens).

| Field | What it holds |
|---|---|
| `format_version` | `1`. A newer number is refused with "update BetterStudio" |
| `id` | 2 to 40 of `a-z 0-9 -`, starting with a letter. No `--`, no `-` at the end, no Windows device name |
| `version` | Three whole numbers, `1.4.0` |
| `status` | `candidate` (not through its checks), `preview` (coverage incomplete, spec §14) or `stable` (spec §15) |
| `use_when` | When to pick it. The only line shown at the start of a session. At most 40 tokens |
| `not_when`, `description`, `outputs` | When not to, what it does, what it gives. At most 60 tokens each |
| `tags` | Up to 8 words of `a-z 0-9 -` that the search matches |
| `requires`, `optional` | Needs. A required tool's needs must be in `requires` |
| `changes` | What a run may leave behind. Holds at least every change its tools have |
| `conflicts` | IDs of skills that can't be in the same project. One side naming the other is enough |
| `[[tools]]` | The tools it runs: `name`, `versions` (each one tested) and `optional`. May be left out |
| `mentions` | Operations a page names but doesn't run through the skill, such as `studio.read`. See below |
| `[[skills]]` | `id`, `from` (that version or later), `below` (earlier than that) and `optional`. May be left out |
| `[[parts]]` | `path`, `kind`, `summary` (at most 30 tokens) and `sources` (IDs from `licenses.json`; `[]` says it is all our own) |

`skill.toml` and `licenses.json` aren't listed as parts. Everything else is.

A field of one line, here or in `licenses.json`, can't hold a line break, a control character, a character 0005 rule 6 bans from IDs as invisible, `<!--` or `-->`. A part can hold line breaks and tabs, but none of the other characters. So a package can't write outside its line in `AGENTS.md`, or change what a person sees before saying yes.

**Naming an operation.** The checker looks in every part for the exact name of each operation this BetterStudio has, not joined to another letter, digit, `_` or dotted word. Each one found must be in `[[tools]]` or `mentions`, and not in both. Each name in `[[tools]]` must be in some part. A declared name this BetterStudio doesn't have is reported, not refused. A person sees both lists before saying yes. A page that describes a tool without naming it isn't caught here. `skills.run` refuses it later. This is checked when a package is checked or installed, not again when BetterStudio gains operations.

| Kind of part | How many | Most tokens | Counts as |
|---|---|---|---|
| `entry` | one, `SKILL.md` | 1,700 | instructions |
| `workflow` | any | 1,500 | instructions |
| `knowledge`, `example`, `template` | any | 2,500 | the rest |
| `notice`, such as a full MIT text | any | 2,500 | the rest |

What BetterStudio adds around a page is at most 250. So an entry page, the project's notes and any one workflow always fit in 4,000, and any two other parts in 6,000. When a skill requires others, installing also checks that all their entry pages and notes and the largest workflow fit together, and refuses if not.

The entry page has six headings, from spec §13.4: When to use, When not to use, Before you start, Steps, What to hand back, Done when. It names the parts to read, and when.

## Files

- UTF-8 text ending in `.md`, `.toml`, `.json`, `.csv`, `.txt` or `.luau`. A `.luau` file is an example to read. Nothing runs it.
- A path is at most 80 characters, with `/` between folders. Each name in it is made of `a-z 0-9 - _ .`, starts with a letter or digit and doesn't end with a dot. Windows device names are refused, with an ending too (`con.md`). The entry page `SKILL.md` is the only name with capitals. No other file or folder may be called `skill.md`, so no two paths are the same when capitals are ignored.
- At most 100 files. `skill.toml` and `licenses.json` are at most 64 KB each. Reading stops at the first limit passed.
- Links are refused, not followed. Empty folders are ignored.
- When a package is read from a folder, a file whose lines all end in CRLF is read as LF. One that mixes them, or has a lone carriage return, is refused. Installed copies have only LF.
- The same ID and version with another checksum is refused. A package from a folder can't use the ID of a skill that comes with BetterStudio.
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

`format_version` and `skills`, by ID in alphabetical order. Each has `version`, `sha256` (the package's checksum), `from` (`betterstudio` or `folder`, for people; nothing trusts it) and, after an update, `previous` with those same three. Unknown fields are refused. It is read again just before it is replaced. If it changed meanwhile, nothing is done. A lock file with conflict marks, a skill named twice or a newer format is refused whole. Needs and conflicts are checked again at every use, because Git can merge two good lock files into a bad one.

**A rollback** puts `previous` back and removes it from the lock, so a second rollback has nothing to go back to and says so. It takes one or more IDs and changes only those, in one step. If the result doesn't fit another skill, for example one updated in the same step, it is refused and names the skills to roll back together.

A skill that is in the lock but not on this computer gives the ID, version and checksum, and says whether to update BetterStudio or ask the person for the folder. If BetterStudio has it, it is simply put back. A skill another one needs can't be removed. If it is missing anyway, the one that needs it stops and names it.

The person's approvals are in `.betterstudio/approved-skills.json` in their home folder, where 2A keeps the choice of Blender. Listing, inspecting, the start of a session, the `AGENTS.md` block and every command with a use ID check them. For a package with no yes here they give only the ID, version and checksum, and say that a person must approve it.

## `betterstudio.overrides/<id>.toml`

`format_version`, `skill`, `notes` (optional, at most 300 tokens, fits every version) and `[[replace]]` with `path`, `fits` (SHA-256s of the parts it was written for) and `text` (the same limits and allowed characters as the part). A part can have several replacements, so one text can be kept for the old version and another written for the new one. A checksum may be in only one of them for each part, so at most one applies. If it is in two, or none applies, the skill stops and names the file. The file's line endings are read as LF before anything is counted or shown. These files come with the project, so they deserve the same trust as its `AGENTS.md`.

## Operations

| Read-only, family `skills` | Changing, family `skills_change` |
|---|---|
| `skills.list`, `skills.inspect`, `skills.use`, `skills.read`, `skills.run`, `skills.report` | `skills.install`, `skills.update`, `skills.rollback`, `skills.remove` |

On the command line they are `betterstudio skills list` and so on. 

- `skills.use` takes `{id}`. `skills.read` takes `{use, skill?, path}`, and `skills.run` takes `{use, skill?, tool, input}`. A use ID is a UUID in lowercase, and anything else is refused before a file is looked for.
- **A needed skill** is named in `skill`. It can be any skill the use fixed, directly or through another. Its entry page is read as `SKILL.md`. An agent that starts it with its own `skills.use` gets a separate use, at the version in the lock.
- **`skills.run`** gives the tool's own status, errors and warnings, unchanged. Its `output` is `{use, skill: {id, version}, tool: {name, version, tested}, result}`, where `result` is what the tool's `output` would be. 2A's failed runs have no output, so pull request 5 adds this one, without `result`, to runs that failed, timed out or were cancelled. An answer with no status, and a refusal because the use isn't known, can't name the skill. The session needs the access the tool itself needs.
- A skill's tool answers aren't counted in the 6,000. `skills.report` shows them apart.

 The command line also has `skills check <folder>` for authors, and `skills index` for the `AGENTS.md` block.

`skills index --write` puts the block in the project's `AGENTS.md`, between the two marker lines in the example. Later changes to the lock refresh it. Only the text between the markers is ever touched. If one is missing or there twice, nothing is written. The lock file decides, and the block only points.

## Counting tokens

Take the text as UTF-8, as it is sent. For a page over MCP or on the command line, that is the plain text with the lines BetterStudio adds. A limit on a part is on the file's own text.

- **A word** is one letter, `A-Z` or `a-z`, and the `a-z` right after it. A capital always starts a new word. It costs its letters divided by 3, rounded up.
- **Spaces and line feeds** are added up over the whole text, and cost that number divided by 3, rounded up.
- **Every other byte** costs one. That includes tabs, carriage returns, digits, signs, and each byte of a letter outside `A-Z a-z`.

| Text | Tokens |
|---|---|
| `Hello World` and a line feed | 5 |
| `mesh.inspect` | 6 |
| `检查` | 6 |
| `SKILL.md`, `knowledge/mesh-faults.md` and `workflows/fix-and-recheck.md` in the example | 487, 446 and 288 |

With `--json`, the command line sends the page inside the result envelope. That costs more, and the limits don't cover it, so the index tells agents to use the plain form.

The 1,000 at the start covers one route: the two `skills` tools over MCP, or the `AGENTS.md` block. The block is for agents without MCP. An agent that reads both gets up to 2,000, and `skills index --write` says so.

## What we measured

On 2026-12-23, on Linux, with throwaway scripts.

**The start of a session,** from `betterstudio mcp` on pull request 34 (`claude/project-thread-efpgdb`): the `initialize` instructions and the tool list, as compact JSON.

| | Bytes | Tokens, our count | Public tokenizers |
|---|---|---|---|
| Instructions, today | 2,875 | 1,271 | 644 to 686 |
| Seven tools, today | 24,162 | 11,144 | about 5,260 to 5,600 |
| [The sketch](session-start-sketch.json), without skills | 5,192 | 2,685 | |
| The sketch's two skills tools, with no skill listed | 1,280 | 662 | |

That leaves 338 tokens for the project's skills, about 7 lines like the example's. If they don't all fit, only IDs are listed. The sketch shows the size, not the wording, and no agent has tried it. The spec's 1,000 to 2,000 (§13.5) doesn't say how to count. Public tokenizers give the whole sketch about 1,500.

**The count** against the highest of `o200k_base`, `cl100k_base` and Anthropic's older public tokenizer. Below 1 is too low.

| Text | One per 3 bytes | Our count |
|---|---|---|
| Tool list, JSON | 1.44 | 1.99 |
| Our decision records | 1.24 | 1.78 |
| Luau, this repository's | 1.07 | 1.63 |
| Luau with one-letter names | 0.75 | 1.29 |
| Blender report, JSON | 1.03 | 1.57 |
| Checksums | **0.56** | 1.45 |
| Base64 | **0.47** | 1.01 |
| Chinese | **0.88** | 2.65 |
| Emoji | **0.48** | 1.44 |
| German, Turkish, Hungarian | 0.82 to 1.23 | 1.30 to 1.59 |
| Finnish, with and without its accents | 0.83 to 0.90 | 1.20, 1.03 |
| Swahili | 0.86 | 1.01 |
| A list of file format names | **0.62** | **0.91** |
| Random letters, as words and unbroken | **0.63 to 0.67** | **0.63 to 0.77** |

So it is an estimate. Every token covers at least one byte, so one per byte is the only bound we can prove without the tokenizer itself. Newer Claude models have one nobody can run offline. [One measurement](https://simonwillison.net/2026/Apr/20/claude-token-counts/) found 1.46 times as many tokens for plain text. Our count has about that much room on English, JSON and this repository's Luau, and not on the rows near 1.

**Sending a page.** An MCP result has two halves, and today both hold the whole output. Codex and Claude Code show their model the data half of a success, and Codex only "when there is any" (0013 rule 9). Copilot CLI hasn't been checked. A result with only the text half leaves a client nothing else to show, so no list of clients is needed. Pull request 5 tries it in each.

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
