# 2B · The skill format in full

For [decision 0019](../../decisions/0019-skill-package-and-lock.md). The fields, limits and names here are part of it. The measurements are why some of them are what they are. What this page left open and the code had to settle is under [Filled in with the code](#filled-in-with-the-code), which counts as much as the rest.

[`example/`](example/) is a project's side of one skill. It is written as if the skill came with BetterStudio. It doesn't: `mesh.inspect` isn't merged yet, and nobody has run this skill.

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
| `version` | Three whole numbers, `1.4.0`, each from 0 to 99999 with no extra zeros in front |
| `status` | `candidate` (not through its checks), `preview` (coverage incomplete, spec §14) or `stable` (spec §15) |
| `use_when` | When to pick it. The only line shown at the start of a session. At most 40 tokens |
| `not_when`, `description`, `outputs` | When not to, what it does, what it gives. At most 60 tokens each |
| `tags` | Up to 8 words of `a-z 0-9 -` that the search matches |
| `requires`, `optional` | Needs, each a name of 1 to 64 `a-z 0-9 _` starting with a letter. A required tool's needs must be in `requires` |
| `changes` | What a run may leave behind, in names of the same form. Holds at least every change its tools have |
| `conflicts` | IDs of skills that can't be in the same project. One side naming the other is enough |
| `[[tools]]` | The toolkit tools it runs: `name`, `versions` (each one tested) and `optional`. May be left out |
| `mentions` | Operations a page names but doesn't run through the skill, such as `studio.read`. Names here and in `[[tools]]` have 0005 rule 6's form for operations |
| `[[skills]]` | `id`, `from` (that version or later), `below` (earlier than that) and `optional`. May be left out |
| `[[parts]]` | `path`, `kind`, `summary` (at most 30 tokens) and `sources` (IDs from `licenses.json`; `[]` says it is all our own) |

`skill.toml` and `licenses.json` aren't listed as parts. Everything else is.

No list has more than 100 entries.

**Characters.** Nothing in a package, and nothing in a project's changes, may hold a character that Unicode 15.1 calls control, format, private use, unassigned, a line or paragraph separator, or default ignorable (which covers variation selectors). Nor may it hold U+2800, which looks blank, or any space but the plain one. In `skill.toml`, `licenses.json` and a project's changes this is about the values as they are read, after escapes such as `\u001b` are decoded. The line feeds that lay those files out are fine. Parts, `notes` and replacement texts may also hold line feeds and tabs. Every other string is one line, and can't hold `<!--` or `-->` either. Parts can. So nothing is hidden from the person who approves a package, and a package can't write outside its line in `AGENTS.md`.

**Naming an operation.** The checker looks in every part for the exact name of each operation this BetterStudio has. It counts unless the character before it is one of `A-Z a-z 0-9 _ .`, or the one after it is one of `A-Z a-z 0-9 _` or a dot followed by one of those. Capitals matter.

- Each name found must be in `[[tools]]` or `mentions`, and not in both. Each name in `[[tools]]` must be in some part.
- `[[tools]]` takes only toolkit tools: operations that `betterstudio tool list` shows. Any other known operation there is refused, and `skills.run` refuses it too.
- A declared name this BetterStudio doesn't have is reported, not refused.
- This is checked by `skills check`, and when a version that is new to the lock file is installed. A version the lock file already names, as current or earlier, is never refused because BetterStudio gained operations or a limit became stricter.
- A page that describes a tool without naming it isn't caught here. `skills.run` refuses it later.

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
- The same ID and version with another checksum is refused. A package from a folder can't start using the ID of a skill that comes with BetterStudio. If BetterStudio later ships a skill with an ID a project already uses, the project keeps its own. An update never moves a skill from a folder to BetterStudio's one of the same name, or back. That takes removing one and installing the other.
- The checksum list has one line for each file, `licenses.json` and `skill.toml` included, sorted by the bytes of the path: SHA-256 in lowercase hex, two spaces, path, line feed. To repeat it on Linux, inside the package:

  ```sh
  find . -type f | sed 's|^\./||' | LC_ALL=C sort | xargs sha256sum | sha256sum
  ```

## `licenses.json`

`format_version` and `sources`. Each source has:

| Field | What it holds |
|---|---|
| `id` | The same form as a skill's |
| `title` | At most 60 tokens |
| `link` | Starts with `https://`. At most 300 printable ASCII characters, no spaces |
| `license` | One SPDX name: at most 64 of `A-Z a-z 0-9 . - +` |
| `credit` | The line we owe. At most 200 tokens |
| `notice` | Only when the full text is owed: the path of that part |

 A part that names a source without an entry here is refused, and so is an entry no part names. The checker can't tell that a text came from somewhere if nobody says so. The example draws on no outside source. For Roblox's docs an entry would be:

```json
{
  "id": "creator-docs-<page>",
  "title": "<title>",
  "link": "<link>",
  "license": "CC-BY-4.0",
  "credit": "Based on \"<title>\" (<link>) by Roblox Corporation, CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Changed by BetterStudio. Not endorsed by Roblox."
}
```

## Filled in with the code

Added on 2026-12-23 with [`toolkit/skill-package`](../../../toolkit/skill-package/README.md), pull request 2 of 2B, and with pull request 3. The page left these open, except two that change what was accepted. They are marked **for Rik to confirm**: naming files is an exception to rule 6 of 0019, and refusing hidden characters in comments is stricter than this page.

**What a message may say**

- **No message repeats a value.** The checker names the file, the field and, for a character that isn't allowed, its code. Rule 6 keeps every text of a package nobody approved away from an agent, apart from its ID, version and checksum, and an error message is a way to reach one.
- **Naming a file is an exception to rule 6 (for Rik to confirm).** A refusal may name a file only when its path has the form under [Files](#files), marked as the package's file. That is up to 80 of `a-z 0-9 - _ . /` that whoever made the package chose. Without it, an author couldn't tell which file is wrong. Nothing else may use it: a good package's parts and notes are given by their entry and line in `skill.toml`.
- **Any other file is given by its number,** never its name, with the length of its path and the place and code of the first character no path may have. The numbers count everything in the folder that isn't a folder, sorted by the bytes of the path, from 1. To see number 3 on Linux or a Mac, inside the package, with every character that isn't plain ASCII as a code:

  ```sh
  find . ! -type d -print0 | LC_ALL=C sort -z | perl -0ne 'chomp; s/[^ -~]/sprintf "\\x%02x", ord $&/ge; print "$_\n" if $. == 3'
  ```

  And in PowerShell on Windows:

  ```powershell
  function Files($in) { Get-ChildItem -LiteralPath ".\$in" -Force | ForEach-Object { if ($_.PSIsContainer -and !$_.LinkType) { Files "$in$($_.Name)/" } else { "$in$($_.Name)" } } }
  $paths = [string[]](Files '')
  $bytes = [string[]]($paths | ForEach-Object { [BitConverter]::ToString([Text.Encoding]::UTF8.GetBytes($_)) })
  [Array]::Sort($bytes, $paths, [StringComparer]::Ordinal)
  $paths[3 - 1] | ForEach-Object { -join ($_.ToCharArray() | ForEach-Object { if ([int]$_ -ge 32 -and [int]$_ -le 126) { $_ } else { '\u{0:x4}' -f [int]$_ } }) }
  ```

- **A folder that couldn't be read** is given the same way, by the length of its path and that character.

- **The line** is given for every finding about a field, a character or a heading that is there. One about a whole file, about the folder or about a missing heading has none. A field that is missing gets the line its table starts on, and none in the file's top table.
- **Entries are counted from 0,** as they are in the file. Fields are compared with each other once all of `skill.toml` can be read, so an entry that can't be read never makes another look wrong.
- A refusal gives its first 20 findings and how many more there are. Notes on a good package are all given, the ones about its tools first.

- **How to find the file is in the message** (the coordinator's call on 2026-12-23, for Rik to confirm). Stage check 5 wants the changed file named, and a name with another form, such as `.DS_Store`, is still given only by its number. The message then has the command below for that computer, on one line, with the number filled in. A person is to run it, because such a name can say anything. Where a message may be shown on one line, it points to `skills inspect` instead.

**In a package**

- **A newer `format_version`** in `skill.toml` or `licenses.json` is looked for before anything else. If the file is an ordinary one of at most 64 KB and our reader takes it as TOML or JSON, "update BetterStudio" is the only finding, whatever else is in the folder. What we would call broken may be right in the newer format. The number must fit in 64 bits, and the reader stops at about 80 levels of TOML or 127 of JSON.
- **Hidden characters are refused in comments too (for Rik to confirm).** The rule on characters also covers the text of `skill.toml` and `licenses.json` as it stands, apart from the line feeds and tabs that lay it out. This page says "the values as they are read", so it is stricter: a comment could otherwise mislead the person who reads the file.
- **The entry page's six headings** are each there once, written `## When to use` and so on, in the order above. Other headings are fine. What counts as a heading is CommonMark's rule, so a line in a code block or a comment doesn't, and neither does one straight under a line of HTML. They are only looked for in a page within its token limit.
- **Refused as contradictions:** an entry that repeats an earlier one of its list, blank text, a tool without a version, a need in both `requires` and `optional`, a `below` that isn't later than `from`, and a skill that needs itself, conflicts with itself or conflicts with one it needs.
- **An optional tool's needs** must be in `requires` or `optional`.
- **A tool this BetterStudio has only in versions the skill doesn't list** is reported, not refused. Its needs and changes can't be checked then. Also only reported: a name in `mentions` that no part has, and a part that `SKILL.md` doesn't name.
- **A tag** has at most 40 characters.
- **`notice`** in `licenses.json` is the path of a part whose kind is `notice`.
- **Every file is at most 64 KB** (65,536 bytes), not only the two above, counted after CRLF is read as LF. A part at its token limit has at most 7,500 bytes.
- **Empty folders are ignored** whatever they are called. Looking stops at 1,000 folders inside the package, empty ones included.
- **`skill.toml` is TOML 1.1.**
- **Only for a version that is new to the lock file:** the token limits, the six headings, and everything about operations and tools. The rest is the form, which every read checks. **No limit of the form may ever go down,** or a version a project already uses could no longer be read.

**In the lock file**

- Skills out of alphabetical order are accepted, because a merge done by hand can leave them so. BetterStudio writes them in order.
- It is at most 1 MB (1,048,576 bytes). One that would only be larger because of its lines and spaces is written without them.
- One that is empty or starts with a byte-order mark is refused, with what to do.
- A `previous` with the current version and another checksum is refused, like any ID and version with two checksums. One that is the same as the current one is accepted: it only means a rollback changes nothing.

**Installing** (pull request 3, with [`toolkit/skill-store`](../../../toolkit/skill-store/README.md)). Where this page was silent, the stricter reading was taken.

- **An agent installs only what BetterStudio comes with.** `skills.install` takes an ID and maybe a version. Without one it picks the version in the lock file, or else the newest that isn't a `candidate`. A `candidate` has to be asked for by its version.
- **Another version than the one in the lock file is an update,** so installing it is refused and names the command that updates. The refusal doesn't say to remove the skill first, because not everyone could bring that version back.
- **A folder is installed only on the command line,** `skills install --folder`, with a terminal for its input and everything it says. There is no option that says yes, and an agent's `--json` is refused. A person who gives an agent a real terminal gives it this too.
- **The yes is saved first,** then the copy, then the lock file. On a second computer the same command asks again, for the package the lock file names, and leaves the lock file as it is.
- **What a person sees before the yes** is everything about the package on this computer. If the lock file names that version already, undeclared operations, passed limits, an ID BetterStudio uses too, conflicts and missing needs don't refuse it, but all are listed, and nothing says that a skill which stops can be used.
- **The author's words stay apart from ours** there. Each row of ours starts with `#`, the question too. Theirs start with `|` and are shown only in plain ASCII without `#`, the letters of Latin-1 and `‘’“”–—…©`. Anything else is shown as its code, such as `\u{2d4c}`, because no list of lookalikes would be complete. So nothing they write can pass for ours at any width. `skills list` and `skills inspect` show their words as written, in any language, still behind `|`, and only what can't be seen as its code.
- **What only the author says isn't put as our finding:** the status is among their words, and it reads "Says it needs". "No problems" is about the package's form only. Of the operations in `mentions`, and of each tool in `[[tools]]` that the skill can't run itself here, it says that the pages name them and may tell the agent to run them, and which of them change something.
- **What the pages name, the skill may run, needs and may leave behind comes last,** in that order, right above the question. Each operation is named once there: one that the skill can't run itself is with those that its pages name. Only exact names are looked for, so if none is found it says that, not that there is none. What BetterStudio itself knows by name is never left out there, and of anything else it says how many more are listed further up. The last lines also count the problems and notes above. All that and the question fit in 80 by 24.
- **The yes is a number** that only the question has, so nothing typed or pasted before it was there can count.
- **"The same ID and version with another checksum is refused"** looks at the lock file, `previous` included. It isn't remembered once the skill is removed.
- **An installed skill that can't be read on this computer** might conflict with a new one, so nothing new is installed until it can be read. In use it only gives a note on the other skills. It can still be removed: the message says so as a person's choice, never as a step for an agent.
- **A need or tool that is missing on this computer doesn't stop installing,** because the lock file is for the whole team. It is said, and stops the skill here, or if it is optional, is said each time. A missing skill, a version outside `from` and `below`, a conflict and a circle do stop installing. A circle through an optional skill counts, also one that only appears once a skill it needs is installed, in the versions that the advice names, or without advice in the newest that fit. Two skills are linked only if the version that is there, or would be installed, is one the other can use.
- **Advice about a needed skill** names every install in order, each tried first with the very check that the command makes, and a `candidate` as one. It never says to remove a skill to make room. Where the needed skill is there in a version that doesn't fit, it names the update first. Where the project's own skill from a folder has the name of the one that is needed, it says that no update will change one into the other.
- **When there is no such way,** the message gives what the install would be refused for, such as a conflict, a circle, too much text together or a skill that can't be read. "No version in this BetterStudio is one of those: update BetterStudio" is only said when no released version is in the range. The search leaves out skills that nothing needs, so it says that no way was found, not that there is none.
- **Removing is only advised where it is the only way out:** for two skills that conflict or need each other in a circle after a merge, and for those that need the one someone asked to remove.
- **Skills outside a circle** go on. One that requires a skill in it stops, and one that only likes it works without.
- **The need `studio`** means that Studio is installed on this computer, not that it is open. A need this BetterStudio doesn't know counts as missing.
- **Which version of a tool runs:** the newest one the skill was tested with. If none is here, the newest later one whose author says it still fits (rule 3). What the skill declares is compared with that version's needs and changes again at each use.
- **The 4,000** for skills that need each other counts all their entry pages, the largest single workflow and 250 around each page. The project's own notes and texts count too: the notes on top of their skill's entry page, and a replaced workflow at the length of the project's text.
- **A changed copy is never repaired silently.** Installing it again puts the good files back and keeps the changed ones beside them. If the copy's list was changed to match, the skill still stops. The file is then only named if BetterStudio comes with the package.
- **A copy that is gone** is put back at the next use if BetterStudio comes with that version. Otherwise a person has to install it from its folder again.
- **A skill another one requires** can't be removed, if the version that is there is one the other can use. Skills in a circle are no reason to keep each other, so a circle that Git merged can be undone. One another does without can be removed too, and that is said. If this BetterStudio can't bring the removed version back, such as one from a folder, the answer says what it would take.
- **Two changes at once** wait for each other for 10 s at most (`timeout`). If something else changed the lock file, also while Windows made us wait to replace it, nothing is done and `retriable` is true. On macOS and Linux the two files are swapped in one step and the one that came out is looked at, so a change of the last instant is put back. If the other program saved once more in between, over ours, that later text is kept in a file that the message names, because only one of the two can be in place. Windows keeps others from writing into the file in that instant, but can't keep a program such as Git from putting a new file in its place ([`toolkit/skill-store`](../../../toolkit/skill-store/README.md) has what is left). If the lock file isn't what was written right after, the change is `unknown` and says how to look.
- **`skills.install`, `skills.update`, `skills.rollback` and `skills.remove` take no `expected_revision`,** and refuse one.
- **`approved-skills.json`** has its own `format_version`, 1, and at most 1 MB. If it is broken or newer, it is left alone, and only the skills from folders stop.

**Updating, rolling back and the project's own changes** (pull request 4). The formats below stay as they were.

- **One step for all that is named.** `skills.update` takes `{skills: [{id, version?}]}` and `skills.rollback` takes `{ids}`. The lock file is replaced once, so all of them change or none does. Skills that need each other's new versions go together, and a refusal names the commands that would work, each tried first with the very check the command makes. If it finds none, it says that no way was found, not that there is none.
- **Without a version, an update goes to the newest one** that is through its checks, and never back to an older one: then nothing is done, and it says so. A named version may be older. `previous` is always the version that was there, so an older one named that way can be rolled back to the later one.
- **Rolling back gives the skill's files byte for byte as they were before the last update.** The lock file is the same again too, if it had no `previous` for the skill before that update, nothing else changed meanwhile, and BetterStudio wrote it (one put together by hand gets its order and spacing). It keeps one version back, so after two updates the first one is no longer named, and a second rollback has nothing to go back to.
- **A skill from a folder** is updated by a person in a terminal, with `skills update --folder` and the same question as an install, which also says which version it takes the place of. The yes is only for taking the place of the version that was shown: if the lock file names another one by then, nothing is changed. One folder at a time, so two skills from folders that need each other's new versions can't be updated in one step. An agent may roll one back, because a person approved the earlier version. If the approval or the good copy is gone, it is refused before anything changes.
- **Only a version that is new to the lock file** gets the checks for new versions. The one in `previous` had them.
- **An update is refused while another installed skill can't be read,** like an install. A rollback isn't, because it is the way out of a bad update: it says what it couldn't check.
- **A changed copy** of the version that is left stays where it is, and the answer says so. A rollback puts the changed files of the version it goes back to aside and keeps them, if BetterStudio comes with the good ones. Otherwise it is refused.
- **The project's own changes are never written by BetterStudio,** not even to help. If they don't fit the version that an update, a rollback or a new install would bring, it is refused before anything changes (`details.reason` is `project_changes`). Decision 0019 asks that of an update. An install is held to the same, because changes stay when a skill is removed, and installing it would only bring a skill that stops. Putting back the files of a version that the lock file names is never refused for this: the skill stops and says so. A version that advice or a refusal names to install is one that the project's changes to it fit. If a skill of the project can't use the version either, the refusal says that first, with the version that would do. The refusal names the file, the line, the part and the checksum of the part as it is in that version. The person then chooses: add the checksum to `fits`, write another text for it, or take the text out. To read the new part before that, take the text out (Git still has it), update, and read it there.
- **If they stop fitting some other way,** such as a merge, the skill stops and so do those that require it. Nothing is left out quietly.
- **A file with a wrong name** in `betterstudio.overrides/` changes nothing. One for a skill that isn't in the project waits for it: it counts once someone installs that skill, and in advice to do so. `skills.list` and `skills.inspect` mention both. A name that only differs in capitals is used on a disk that ignores them, as on most Macs and Windows PCs, and not on others. There they say that it is used and should be renamed. A name with other signs than letters, digits, `.`, `_` and `-` is only counted, and one that starts with a dot is left out.
- **What they can change is text.** They can't replace `SKILL.md`, `skill.toml` or `licenses.json`, and there is no field for a tool, a need or a permission. A text that names an operation gives the skill nothing: what it may run is only in the package's own `skill.toml`. The file is at most 64 KB, blank notes and texts are refused, and a link in its place isn't followed.
- **They need no yes,** because they come with the project (see below). `skills.inspect` gives which parts they replace and whether they add notes, not their text.
- **Copies are never removed yet.** A project that updates often keeps every version's copy in `.betterstudio/skills/`, which isn't in Git.

**Using a skill, and the list in `AGENTS.md`** (pull request 5a). The formats below stay as they were.

- **What an agent gets** is one text, the same bytes from the command line and over MCP: a few lines of ours, then the page. The first line names the skill, its version and the use. Warnings come first, each marked as one. **The last of our lines says whose words follow:** the skill's own, "whatever it says", or the project's own text for that part. The project's notes come before the entry page, not after it. So all that isn't the author's is said before the author's first word, and nothing in a package can take it back, pass for the project's words, or hide them behind a code block that it leaves open. Over MCP the text is sent alone, with no `structuredContent`. `skills.use` and `skills.read` give `{use, skill: {id, version}, path, tokens, text}` with `--json`.
- **Every token of that text counts,** our lines too, and so does each reading of the same page. An error costs nothing. A page that would pass a limit isn't sent, and `details` has `limit`, `used` and `needed`. A new use counts from zero: the limits keep one job small, and don't stop an agent that wants more.
- **What is said around the entry page** has room for 250 tokens. Needed skills and what the skill lacks are named as far as they fit. Otherwise the text says how many there are and that `skills.report` or `skills.inspect` names them.
- **`skills.use`, `skills.read` and `skills.report` take no `idempotency_key`** (`not_taken`), and the MCP tool `skills` doesn't offer it. A repeat would get the first answer, which isn't checked again and isn't counted.
- **A use fixes the skill and every skill it requires.** An optional one isn't fixed. An agent starts it with its own `skills.use`.
- **All packages of a use are checked at each command,** not only the one that is read. If one changed, or lost its approval, the use can't go on and says why. A package that BetterStudio comes with is good without its copy.
- **The file of a use** has its own `format_version`, 1, and is at most 4 MB. `skills` in it has the form of the lock file. `last_command` is in seconds since 1970. A file that was changed so that it doesn't fit is refused, and nothing says what was in it. Someone who may edit it can lower what was counted. Starting a use removes the files of uses that have ended.
- **A connection that breaks** while a page is sent makes the MCP server ask once more, so that page may count twice.
- **A read-only session can use skills.** What is written is only ours, in `.betterstudio/skill-uses/`, which isn't in Git.
- **`skills index`** runs in the command line itself, without the daemon. Without `--write` it prints the block. If there is no block, `--write` puts it at the end of the file, or makes the file. It is refused where `max_access` is `read_only`.
- **At most 1,000 tokens,** counted as in a file with Windows line ends, which cost more. So the block is the same in every file. If the lines don't fit, the block has only the IDs, and if those don't fit either, only how many skills there are. With no skill it says so.
- **`skills.install`, `skills.update`, `skills.rollback` and `skills.remove`** refresh a block that is there, and so do `skills install --folder` and `skills update --folder`. They report `AGENTS.md` as a second change, with a record, and its state in `agents_file`. A dry run gives `planned`. They do it also when there is nothing to change in the lock file, because BetterStudio may have been stopped between the two files before. If the block can't be refreshed, the change of the skills stands, and a warning says why and what to run. A project whose `AGENTS.md` has no block hears nothing about it. One that can't be read may have it, so there the warning comes. If something else changed the file right after, so that what it says isn't known, its change is `unknown` and the result `partially_applied`, or `failed` if the lock file didn't change. A `skills.remove` or `skills.rollback` that was stopped between the two files is refused when it is run again, because the lock file is already changed. That error says that the list is out of date, and `skills index --write` puts it right. It says nothing about a list that can't be refreshed, such as one with a person's words in it.
- **Nothing is written to `AGENTS.md`** when a marker line is missing, there twice, changed, not on a line of its own or from a newer BetterStudio, or when the file is a link, isn't UTF-8, or is or would be over 1 MB. Nor when something is between the markers that this BetterStudio can't have written, such as a person's words after someone moved a marker, or what Git left of a merge: the message asks to move it out. A skill's line counts as ours only with the `use_when` of a version of it that comes with BetterStudio, or with the fixed words for a skill from a folder. A bare `` - `id` `` counts only in a list that has just the IDs, and there a person's own bare line would be lost. Blank lines don't matter. The file keeps its line ends, and its permissions on macOS and Linux. A change of someone else's at the same moment is kept as for the lock file, with the same gaps ([`skill-store`](../../../toolkit/skill-store/README.md#stopping-halfway)): a program that is halfway through saving the file gets 20 ms to go on, and what it writes later than that is lost.

**Running a skill's tools** (pull request 5b), with `skills.run`, and `skills.run_change` for a tool that changes something:

- **Refused before anything starts,** with the reason in `details`: a use that isn't there (`not_a_use`), a skill the use doesn't have (`unknown_skill`), a tool that isn't in `[[tools]]` (`undeclared_tool`), a need or a change that the skill doesn't say (`undeclared`), a tool that no skill runs (`never_for_a_skill`), one for the other command (`other_command`), and one that isn't here or not in a version that fits (`not_a_tool`, `tool_missing`, `tool_version`). All of a use's packages are checked first, as for a page.
- **It is the tool's own run.** Access, folders, needs, limits, dry run, key and cancel are checked and work as when the agent runs the tool itself. `skills.run` takes no key, like the tools it runs. For `skills.run_change`, a key belongs to that command: sent to the tool itself, it is another request.
- **`studio_id`** that the input leaves out is filled in from the project's choice, as for the tool itself.
- **`skills.report` has `tools`,** `[{skill, tool, version, calls, tokens}]`: how often the use called each tool and got its answer, and the tokens of what came back. A dry run counts, and so does a call that the tool itself refused. No limit counts them. A call that can't be noted within 2 s still gives its answer, with a warning that only the report may lack it.
- **Once the tool has ended, its answer is given,** whatever comes after that: a cancel, the time limit, or a use that another command has.

**`skills check <folder>`** exits 0 for a good package and 2 for a refused one, one with a newer format included. It exits 1 when the computer couldn't read a file or folder, which says nothing about the package. It needs no daemon and no project, and with `--json` prints [`skill-check-report`](../../../sdk/schemas/skill-check-report.schema.json) or the usual error with the findings in `details`.

## `betterstudio.lock.json`

`format_version` and `skills`, by ID in alphabetical order. Each has `version`, `sha256` (the package's checksum), `from` (`betterstudio` or `folder`; never a reason to trust it) and, after an update, `previous` with those same three. The ID and version are the ones in the package's own `skill.toml`, and a package that says otherwise is refused. Unknown fields are refused. IDs and versions have the forms above, and a checksum is 64 of `0-9 a-f`. All of them, `previous` included, are checked before anything is shown or a path is made from one. If one is wrong, the whole file is refused, without repeating the value. It is read again just before it is replaced. If it changed meanwhile, nothing is done. A lock file with conflict marks, a skill named twice or a newer format is refused whole. Needs and conflicts are checked again at every use, because Git can merge two good lock files into a bad one.

**Copies.** A copy stays as long as the lock file names it, in `previous` too, or an open use needs it. Only then may a clean-up remove it. BetterStudio can't get a package from a folder again, so without the earlier copy that skill couldn't be rolled back. If it is gone anyway, the rollback is refused before anything changes.

**A rollback** puts `previous` back and removes it from the lock, so a second rollback has nothing to go back to and says so. It takes one or more IDs and changes only those, in one step. If the result doesn't fit another skill, for example one updated in the same step, it is refused and names the skills to roll back together.

A skill that is in the lock but not on this computer gives the ID, version and checksum, and says whether to update BetterStudio or ask the person for the folder. If BetterStudio has it, it is simply put back. A skill another one needs can't be removed. If it is missing anyway, the one that needs it stops and names it.

The person's approvals are in `.betterstudio/approved-skills.json` in their home folder, where 2A keeps the choice of Blender. Listing, inspecting, the start of a session and every command with a use ID check them. The `AGENTS.md` block doesn't: it is the same on every computer, and shows only the ID of a skill from a folder. For a package with no yes here, listing and inspecting give only the ID, version and checksum, and say that a person must approve it. The start of a session doesn't list it. It says in one line how many of the project's skills can't be used here, which counts those that wait for a yes, and that `skills.list` says why.

## `betterstudio.overrides/<id>.toml`

`format_version`, `skill`, `notes` (optional, at most 300 tokens, fits every version) and `[[replace]]` with `path`, `fits` (SHA-256s of the parts it was written for) and `text` (the same limits and allowed characters as the part). A part can have several replacements, so one text can be kept for the old version and another written for the new one. A checksum may be in only one of them for each part, so at most one applies. If it is in two, or none applies, the skill stops and names the file. The file's line endings are read as LF before anything is counted or shown. These files come with the project, so they deserve the same trust as its `AGENTS.md`.

## Operations

| Read-only, family `skills` | Changing, family `skills_change` |
|---|---|
| `skills.list`, `skills.inspect`, `skills.use`, `skills.read`, `skills.run`, `skills.report` | `skills.install`, `skills.update`, `skills.rollback`, `skills.remove` |

`skills.run_change` is in the family `scene_change`, with the tools that it runs. Many clients keep a person's "always allow" for a whole family, and one given for installing skills must not also allow changes to the open place. The coordinating agent chose this while Rik was away (2026-12-24), **for Rik to confirm.** The text of `skills` says where to find it.

On the command line they are `betterstudio skills list` and so on. It also has `skills check <folder>` for authors, and `skills index` for the `AGENTS.md` block.

- `skills.use` takes `{id}`. `skills.read` takes `{use, skill?, path}`, and `skills.run` and `skills.run_change` take `{use, skill?, tool, input}`.
- **A needed skill** is named in `skill`. It can be any skill the use fixed, directly or through another. Its entry page is read as `SKILL.md`. An agent that starts it with its own `skills.use` gets a separate use, at the version in the lock.
- A skill's tool answers aren't counted in the 6,000. `skills.report` shows them apart.

**A use** is the file `.betterstudio/skill-uses/<use ID>.json`. The ID is a UUID in lowercase, and anything else is refused before a file is looked for. The file holds the ID, version and checksum of the skill and of every skill it needs, a copy of the project's changes to them, the tokens sent so far and the time of the last command. It isn't trusted: on every command the values must have the right form, the checksum must be one BetterStudio released or the person approved, and the files must match it, the ID and version in their `skill.toml` included. The bytes that were checked are the bytes that are sent. A use that isn't there or has ended is refused, and the agent starts a new one.

**`skills.run`:**

- It gives the tool's own status, errors and warnings, unchanged. Its `output` is `{use, skill: {id, version}, tool: {name, version, tested}, result}`, where `result` is what the tool's `output` would be.
- 2A's failed runs have no output, so pull request 5 adds this one, without `result`, to runs that failed, timed out or were cancelled. An answer with no status, and a refusal because the use isn't known, can't name the skill. Nor can one that is cancelled while it still waits for another run of the same use: no tool has started, so it names `skills.run` and has no output.
- It can be cancelled like any tool. Its descriptor has the `tool` part, with no needs, `saved_answers` as its only change, and the longest limits a tool may have. Its description says that the tool it runs may need more and leave more behind. So [0017](https://github.com/rbrusilovski/BetterStudio/pull/34) applies as it is. Its name keeps it in the family `skills`, not `tools`. `tool list` leaves it out, and no skill can run it. A run ends at the tool's own time limit. One that doesn't end then, or doesn't heed a cancel, is answered for 5 s later, as for the tool itself, with the tool's name and limit and the same `output` without `result`.
- It is marked read-only, so it runs only read-only tools.

**`skills.run_change`** runs the tools that change something. Rik chose a separate command for them (2026-12-24). It works as `skills.run` does, and also:

- It needs write access, like the tool itself. The skill must have declared the tool, and in `changes` everything the tool may leave behind. The tool's own checks and limits stay as they are.
- Each of the two commands refuses the other's tools (`other_command`), so nobody changes something through a command that is marked read-only.
- **Some tools are run by no skill,** whatever it declares: one that uploads, publishes or spends money, one that can't be undone, one that changes BetterStudio itself, and one that leads a person to an upload (now `asset.import_by_hand`). A skill that has one in `[[tools]]` stops, or does without it if it is optional, and `skills check` notes it. A page can name it in `mentions`. The agent then runs it itself, with all that it asks for.
- A lost answer is settled as after the tool itself: the same request with the same key builds nothing twice, and the read to run is the tool's own, such as `asset.check`.
- A saved evidence record names `skills.run_change` as its operation.

**The `AGENTS.md` block.** `skills index --write` puts it in the project's `AGENTS.md`, between the two marker lines in the example. Later changes to the lock file refresh it. Only the text between the markers is ever touched. If one is missing or there twice, nothing is written.

- The same lock file gives the same block on every computer. The words around the list are fixed for `v1`, which the first marker names. Skills are in order of ID.
- A skill with `from` `betterstudio` gets its `use_when` line. One from a folder gets only its ID and "ask `betterstudio skills list` when to use it", on every computer, also where it is approved.
- **Over MCP the list is in the server's instructions,** in words of its own (`sdk/cli/src/mcp/skills.rs`). It is made for this computer at the start of each session, so there a skill from a folder that was approved here does get its line, and one that isn't ready is only counted.
- A computer that can't make a line, because its BetterStudio is older and doesn't have that skill or because `from` isn't true, leaves the block as it is and says so.

## Counting tokens

Take the text as UTF-8, as it is sent. For a page over MCP or on the command line, that is the plain text with the lines BetterStudio adds. A limit on a part is on the file's own text.

- **A word** is one letter, `A-Z` or `a-z`, and the `a-z` right after it. A capital always starts a new word. It costs its letters divided by 3, rounded up.
- **Spaces** are added up over the whole text, and cost that number divided by 3, rounded up.
- **Every other byte** costs one. That includes line feeds, tabs, carriage returns, digits, signs, and each byte of a letter outside `A-Z a-z`.

| Text | Tokens |
|---|---|
| `Hello World` and a line feed | 6 |
| `mesh.inspect` | 6 |
| `检查` | 6 |
| `SKILL.md`, `knowledge/mesh-faults.md` and `workflows/fix-and-recheck.md` in the example | 507, 456 and 293 |

With `--json`, the command line sends the page inside the result envelope. That costs more, and the limits don't cover it, so the index tells agents to use the plain form.

The 1,000 at the start covers one route: the two `skills` tools over MCP, or the `AGENTS.md` block. Over MCP the list of the project's skills in the server's instructions may take 350 more (decision 0019 rule 11, changed 2026-12-24). The block is for agents without MCP. An agent that reads both gets up to about 2,400, and `skills index --write` says so.

## What we measured

On 2026-12-23, on Linux, with throwaway scripts.

**The start of a session,** from `betterstudio mcp` on pull request 34 (`claude/project-thread-efpgdb`): the `initialize` instructions and the tool list, as compact JSON.

| | Bytes | Tokens, our count | Public tokenizers |
|---|---|---|---|
| Instructions, today | 2,875 | 1,272 | 644 to 686 |
| Seven tools, today | 24,162 | 11,144 | about 5,260 to 5,600 |
| [The sketch](session-start-sketch.json), without skills | 5,192 | 2,685 | |
| The sketch's two skills tools, with no skill listed | 1,416 | 737 | |

On 2026-12-24 the start was 4,645 with no skill in the project, 398 of it instructions, and at most 5,000 with as many skills as the list takes, also with `--read-only`. The target is 5,000 since then.

The sketch has every field rule 11 keeps. That leaves 263 tokens for the project's skills: about 5 lines like the example's, and one line for skills that wait for a yes. If the lines don't all fit, only IDs are listed. The sketch shows the size, not the wording, and no agent has tried it. The spec's 1,000 to 2,000 (§13.5) doesn't say how to count. Public tokenizers give the whole sketch about 1,500.

**The count** against the highest of `o200k_base`, `cl100k_base` and Anthropic's older public tokenizer. Below 1 is too low.

| Text | One per 3 bytes | Our count |
|---|---|---|
| 995 Markdown files, from this repository, Rust and Node packages | | 1.34 or more, 1.80 in the middle |
| The example's three pages | | 1.67 to 1.71 |
| Luau, this repository's | 1.07 | 1.69 |
| Luau with one-letter names | 0.75 | 1.32 |
| Tool list, JSON | 1.44 | 1.99 |
| Blender report, JSON | 1.03 | 1.70 |
| Checksums | **0.56** | 1.47 |
| Base64 | **0.47** | 1.02 |
| Chinese | **0.88** | 2.65 |
| Emoji | **0.48** | 1.44 |
| One text, the Declaration of Human Rights, in 528 languages | | 97 below 1, the lowest **0.86**. Half are above 1.10 |
| File extensions, one a line, as bullets, with commas | | **0.87, 0.96, 0.94** |
| Random letters, unbroken | 0.63 | **0.63** |
| Random words of 3 letters | | **0.69** |
| Words picked to fool it, 3 tokens in 3 letters | | **0.50** |

The review of this page cut the 528 texts differently and found 0.84 as the lowest. Counting every line feed as one token, not a third, took the list with one item a line from 0.61 to 0.87. It costs a normal page about 3%.

**What that means for the limits.** 4,000 tokens by our count are about 2,400 real ones for pages like the example's, up to about 4,800 in the worst language tried, and 8,000 for text made to fool it. Nothing breaks when a page costs more: the agent has less room left. BetterStudio's own skills are in English, and a person approves any other. Even one token per byte isn't certain: Anthropic's older tokenizer gives the 3-byte sign ﷺ 15 tokens. Newer Claude models have one nobody can run offline. [One measurement](https://simonwillison.net/2026/Apr/20/claude-token-counts/) found 1.46 times as many tokens for plain text. Our count has room for that on most Markdown, JSON and this repository's Luau, and not on the rows near 1.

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
