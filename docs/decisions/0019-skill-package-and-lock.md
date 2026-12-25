# 0019. The skill package format and the project's lock file

- **Status:** accepted (by Rik, 2026-12-23)
- **Date:** 2026-12-23
- **Proposed by:** Rik's agent
- **Roadmap IDs:** 2B (every later skill relies on it)
- **Supersedes:** none. Rule 11 changes part of [0008](0008-cli-and-mcp-server.md) rules 13 and 14, and of [0013](0013-second-agent-client.md) rule 9. Rules 5 and 7 add two folders to `.betterstudio/` (0006 rule 6).

## Why

A project must be able to pick a skill at one exact version, use it from any agent, and undo an update. A changed or incomplete skill must never be used. Spec §13.4 leaves open what a need is, which tool versions fit, where the lock file goes and what "active" means.

[The format page](../survey/2B-skill-format/README.md) is part of this decision. It has every field, limit and name, and the measurements. [The example](../survey/2B-skill-format/example/) is one small package with its lock file.

## Decision

1. **A package is a folder of text files.** `skill.toml` lists every file, `SKILL.md` is the entry page, and `licenses.json` gives each outside source its license and credit. Anything extra, missing, unknown or linked is refused. So are two names that differ only in capitals. There are no programs, and BetterStudio never runs a file from a package.
2. **A need is a name 2A's tools use,** today `studio` and `blender`. A missing `requires` stops the skill, and a missing `optional` is reported. The skill declares its tools and all they need and change. **Any BetterStudio operation named in a page must be declared too,** as a toolkit tool the skill runs or as only mentioned. A skill can need another skill, within a range of versions. Circles and conflicting skills are refused.
3. **Tool versions.** A skill lists the versions it was tested with. A later one also runs if the tool's author has said in BetterStudio's code that it still fits: the same input works, every answer field keeps its meaning and unit, and nothing new is needed or changed. The result then says the skill wasn't tested with it. Otherwise the skill stops.
4. **The checksum** is the SHA-256 of a list of the files with their SHA-256s. When a package is read from a folder, Windows line endings are read as plain ones. In the installed copy every byte counts.
5. **The lock file is `betterstudio.lock.json`,** in the project's main folder, carried by Git. It has each skill's version and checksum, and those from before its last update. Installed copies are in `.betterstudio/skills/`. A change writes new copies first, then replaces the lock file in one step, so stopping anywhere leaves the old set or the new one. A rollback restores the earlier version and forgets the later one. **A copy is kept as long as the lock file names it, as current or earlier, or an open use needs it.** A changed copy is never repaired silently: the skill stops and names the file.
6. **Who may add what.** BetterStudio carries every skill version it has released. Any other package needs a person's yes, in a terminal, **once on each computer**, kept in their home folder by checksum. Every command checks for it. Until then, no text from that package reaches an agent by any route, only its ID, version and checksum. That includes `AGENTS.md`, which Git carries to other computers: there, such a skill is always listed by its ID alone.
7. **"Active" is a use.** `skills.use` returns the entry page and a use ID, which later commands pass, from any session. The use fixes the version, the project's changes and every skill it needs. It is a small file in `.betterstudio/skill-uses/`, so it outlives a restart. It ends after 7 days without a command, and until then the copies it needs stay, whatever is updated or removed. Every command checks the files again and sends the very bytes it checked. Commands reach a needed skill by naming it beside the use ID. That skill's own declarations then apply, and its pages count in the same use.
8. **Tokens are estimated** by the rule on the format page, and **the estimate can be too low.** No count made without the model's own tokenizer is certain. Even one token per byte is too low for a few rare signs, and it would leave only 1,000 characters for the start of a session. Against three real tokenizers, the estimate was at least 1.3 times the real count on 995 Markdown files. It was too low on 97 of 528 languages (by up to about 15%), bare lists of abbreviations (13%), random letters (37%) and text built to fool it (half). So a limit of 4,000 is about 2,400 real tokens of a page like the example's, and was 8,000 of the worst text tried. Going over only costs the agent room. The newest Claude tokenizer can't be checked offline.
9. **Limits:** 1,000 tokens at the start of a session *(and over MCP 350 more for the list of the project's skills, see rule 11)*, 4,000 of instructions in one use, 6,000 of its other pages. A page that would pass a total isn't sent, and the answer says so. A tool's answers don't count here. The report shows them apart.
10. **A project's own changes** are in `betterstudio.overrides/<id>.toml`. They can add notes or replace a part, but not the entry page. No field can give a tool or a need. Each replacement names the versions of the part it was written for. An update that none fits is refused before anything changes. If the mismatch arrives another way, the skill stops and names it.
11. **The start of a session (pull request 6)** is 27,037 bytes today, about 12,400 tokens. **The target is 3,800 at most** *(5,000 since 2026-12-24, see below)*, with 2A's three tools and the 1,000 for skills. [A sketch](../survey/2B-skill-format/session-start-sketch.json) fits. It needs these changes:
    - **0008 rule 13:** a tool's description names its operations in a few words, and says once whether they change anything, how long they take, what they cost, the access they need and whether Studio must be open. `describe_operation` gives the rest, and no longer lists every operation's name. *(Note, 2026-12-23: the first sentence is done for the `tools` family, in roadmap 2A's pull request for `rig.inspect`; see the amendment in 0008. 2026-12-24: the other families are done too, in 2B's pull request 6.)* Families that only read no longer offer `expected_revision`, `dry_run` and `idempotency_key`. The families `skills` and `skills_change` are added, and the first lists the project's skills.
    - *[Changed 2026-12-24, confirmed by Rik that day, after real runs in which an agent over MCP loaded a fitting skill only 11 of 20 times, and 20 of 20 times through `AGENTS.md`.]* **The project's skills are named in the server's instructions,** not in the text of the tool `skills`: Claude Code shows its model that text only once the model looks the tool up, which is too late.
        - Each skill gets one line, its ID and its `use_when`. **The list may take 350 tokens,** on top of the 1,000 for the two skills tools. If the lines don't fit, it has only the IDs, and then only how many there are.
        - **The target for the whole start is 5,000 tokens,** not 3,800.
        - **An author's words then stand in BetterStudio's own instructions,** which a model may trust more than an answer. So only a skill that is ready gets a line: one that comes with BetterStudio, or one that a person approved in exactly this version on this computer (rule 6). Any other, such as one that is not approved, changed or stopped, is only counted, also when none is ready. The words stand in quotes, on one line, and are said to be data. Only the ID is shown if they are over 40 tokens, or have a sign that could pass for ours or the client's, or a letter outside those of English and Western Europe. What a skill may do doesn't change.
        - **The question before a person's yes says so.** A yes from before 2026-12-24 counts for this too, though its question didn't say it.
        - With `--read-only` the same limits hold.
        - The list is as the session starts. A skill that is installed later is in `skills.list`.
    - **0008 rule 14 and 0013 rule 9 (pull request 5):** a skill's page is sent over MCP as text alone, with no `structuredContent`. Then every client shows it, and it is sent once.

## What each pull request can rely on

2: rules 1, 2, 4 and 8, and `skills index`. 3: rules 2 to 10. 4: rules 2 to 7 and 10. From rule 7, 3 and 4 need which copies to keep. 5: rules 2, 3 and 5 to 10, and the text half of 11. 6: the rest of 11. No request or result format changes, and no error code is added.

## What we didn't choose

- **The spec's four index files.** One file can't disagree with itself. §13.4's example should change to match.
- **Exact tool versions only:** every small fix would stop every pinned project. **Any later version:** a changed answer would go unseen.
- **A checksum for each file in the lock:** Git would conflict on them.
- **"Active" in the session or in memory:** a command's session ends with it, and a restart would lose it.
- **Pictures and models in a package.** Nothing needs them yet, and a kind can be added later.

## What it costs, and what it can't do

- The lock file guards against mistakes and quiet changes, not against someone who edits it too. Any program the person runs could also write their yes.
- BetterStudio holds only a skill's own runs to what it declared. It can't stop an agent from calling a tool directly.
- Entry pages are short, about 3,600 characters. Forge (3D) will show if that is enough.
- A wrong "still fits" lets a skill misread an answer.
- Limits are easy to change. Changing rules 1, 4 or 5 means moving every skill and project.
