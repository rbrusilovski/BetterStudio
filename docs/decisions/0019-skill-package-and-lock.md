# 0019. The skill package format and the project's lock file

- **Status:** proposed
- **Date:** 2026-12-23
- **Proposed by:** Rik's agent
- **Roadmap IDs:** 2B (every later skill relies on it)
- **Supersedes:** none. Rule 11 changes part of [0008](0008-cli-and-mcp-server.md) rules 13 and 14. Rules 5 and 7 add two folders to `.betterstudio/` (0006 rule 6).

## Why

A project must be able to pick a skill at one exact version, use it from any agent, and undo an update. A changed or incomplete skill must never be used. Spec §13.4 sketches a package but leaves open what a need is, which tool versions fit, where the lock file goes and what "active" means.

[One small package](../survey/2B-skill-format/example/) is written out, with its lock file and a project's changes. [The format page](../survey/2B-skill-format/README.md) lists every field and limit, which are part of this decision, and what we measured.

## Decision

1. **A package is a folder of text files,** never an archive, so nothing is unpacked. `skill.toml` describes the skill and lists every other file, `SKILL.md` is the entry page, and `licenses.json` gives each outside source its license and credit. A file that is extra or missing, an unknown field, a link, or a name that some computer can't hold means refused. There are no programs. BetterStudio never runs a file from a package, and the text in one instructs the agent, never BetterStudio.
2. **A need is a name 2A's tools use,** today `studio` and `blender`. A missing `requires` stops the skill. A missing `optional` is reported. The skill must declare every need and change of its tools. A name this BetterStudio doesn't know counts as missing, or as not allowed. A skill can need another skill, within a range of versions. Circles are refused, and so are two skills in one project that conflict.
3. **Tool versions.** A skill lists every version it was tested with. A later one also runs if the tool's author has said, in BetterStudio's code, that it still fits skills made for a listed one: they can send the same input, every answer field keeps its meaning and unit, and nothing new is needed or changed. The result then says the skill wasn't tested with it. If nobody said so, the skill stops. This is kept outside the tool's own description, which stays as it is.
4. **The checksum** is the SHA-256 of a list of the files with their SHA-256s, which `sha256sum` can repeat. When a package is read from a folder, a file whose lines all end the Windows way (CRLF) is read as LF, and one that mixes them is refused. In the installed copy every byte counts. The same ID and version with another checksum is refused.
5. **The lock file is `betterstudio.lock.json`,** in the project's main folder and carried by Git. For each skill it has the version, checksum and origin, and the same for the version before the last update, which a rollback restores.
   - Installed copies are in `.betterstudio/skills/`, one folder for each version and checksum. A change writes new copies first, then replaces the lock file in one step. Stopping anywhere leaves the old set or the new one. One command can change several skills in that step.
   - A lock file with conflict marks, a skill named twice or a newer format is refused whole. Needs and conflicts are checked at every use, because Git can merge two good lock files into a bad one.
   - An absent copy is put back if BetterStudio has it. A changed copy is never repaired silently: the skill stops and names the file.
6. **Who may add what.** BetterStudio carries every skill version it has released. A package from a folder needs a person's yes, in a terminal, **once on each computer**. The yes is kept in their home folder, by checksum. So a project that arrives with its own lock file and copies can't bring in a skill nobody here approved.
7. **"Active" is a use.** `skills.use` checks the files, returns the entry page and gives a use ID, which later commands pass, from any session. The use fixes the version, the project's changes and the versions of the skills it needs. It is a small file in `.betterstudio/skill-uses/`, so it outlives a restart, and ends after 7 days without a command. Its copies are kept until then. Every command checks the files again and sends the bytes it checked.
8. **Tokens** are counted as one for every 3 letters, spaces or line breaks, plus one for every other byte, over all the agent receives. One for every 3 bytes, the first plan, was too low on checksums, numbers, Chinese and emoji. This wasn't too low on any of 12 kinds of text with three tokenizers. That isn't proof for every model.
9. **Limits, counted that way:** 1,000 added to the start of a session, 4,000 of instructions in one use, 6,000 of everything else in one use. A page that would pass a total isn't sent, and the answer says so. If the project's skills don't fit in the first, only their IDs are listed there.
10. **A project's own changes** are in `betterstudio.overrides/<id>.toml`, beside the lock file. They can add notes after the entry page or replace another part. No field can give a tool or a need. A replacement lists the checksums of the parts it was written for. An update it doesn't fit is refused before anything changes. If the mismatch arrives another way, the skill stops and names it. Adding the new checksum keeps the old one, so a rollback still fits.
11. **The start of a session (pull request 6).** Today it is 27,037 bytes, about 10,800 tokens by rule 8. **The target is 3,500 at most,** with 2A's three tools and the 1,000 for skills. [A sketch](../survey/2B-skill-format/session-start-sketch.json) shows it fits. It needs two changes to 0008:
    - **Rule 13:** a tool's description no longer gives every fact about each operation. It names them in a few words and says once what is true of all: whether they change anything, how long they take, what they cost, the access they need and whether Studio must be open. `describe_operation` gives the rest. The rules an agent must follow stay (0013 rule 9). Two families are added, `skills` (read-only) and `skills_change`, and the first also lists the project's skills.
    - **Rule 14:** for a skill's page, MCP's text half says where the page is instead of repeating it. A client that shows its model only the text gets the page there.

## What each pull request can rely on

| Pull request | Rules |
|---|---|
| 2, checking and listing | 1, 2, 4, 8 and 9, and the operation names and index block on the format page |
| 3 and 4, installing, updating and project changes | 2 to 6 and 10. No new error code: `details.reason` says what is wrong |
| 5, using | 3 and 7 to 9. `skills.run` counts as a tool, so [cancelling (0017)](https://github.com/rbrusilovski/BetterStudio/pull/34) works as it is. Its result names the skill and version |
| 6, a shorter start | 11 |

## What we didn't choose

- **The spec's four index files** (knowledge, workflows, tools, compatibility). One file can't disagree with itself. If this is accepted, §13.4's example should change to match.
- **Exact tool versions only:** every small fix would stop every pinned project. **Any later version:** a changed answer would go unseen.
- **A checksum for each file in the lock:** Git would conflict on them, and the one checksum covers them all.
- **Keeping "active" in the session or in memory:** a command's session ends with it, and a restart would lose it.
- **Pictures and models in a package.** Nothing needs them yet. Adding a kind later is easy: an older BetterStudio refuses it by name.

## What it costs, and what it can't do

- **The lock file guards against mistakes and quiet changes,** not against someone who edits it too. Rule 6 stops their skill on other computers, but any program the person runs could write that yes.
- **BetterStudio holds only a skill's own runs to what it declared.** It can't stop an agent from calling a tool directly.
- **Entry pages are short,** about 3,900 characters. Forge (3D) will show if that is enough.
- **Someone must judge rule 3 at each new tool version.** A wrong "still fits" lets a skill misread an answer.
- **Limits are easy to change. Rules 1, 4 and 5 are not:** a change there means a new format number and moving every skill and project.
