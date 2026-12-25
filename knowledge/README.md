# knowledge

`betterstudio-knowledge`: a copy of the outside sources that [decision 0016](../docs/decisions/0016-outside-sources.md) accepts, built on each computer from the same commits (roadmap 2D, spec §14).

**The repository is public and the copy isn't.** Nothing fetched, and nothing built from it, may be committed, put in a pull request, printed by a test or saved as evidence. What may be public is our own words, links, short credited samples and our own findings. From the engine data (row 3b: types, signatures, security and so on), nothing.

This crate builds and reads the copy, called the snapshot, looks exact API names up in it, finds passages for plain questions, beside what BetterStudio measured in Studio itself, and checks a script's Roblox names.

## Commands

A person runs these in a terminal. Agents have `lookup`, `search`, `read` and `check` too, as `knowledge.lookup` and so on. No daemon operation or MCP tool starts a download or changes which copy is in use.

| Command | What it does |
|---|---|
| `betterstudio knowledge fetch` | Checks the licenses, downloads the pinned commits (about 10 MB) and builds the snapshot (about 35 MB). The first one is in use at once. A later one waits |
| `betterstudio knowledge status` | Shows the sources, commits, dates and Studio build, what is missing, any damage, and the copies that aren't in use |
| `betterstudio knowledge changes` | Counts what the update that waits changes, and says whether it makes answers worse by the rule. `--all` names every API name and page |
| `betterstudio knowledge use` | Answers come from the update from now on. The copy from before is kept. An update that [makes answers worse](#when-an-update-is-worse) is refused |
| `betterstudio knowledge discard` | Deletes the update that waits |
| `betterstudio knowledge back` | Returns to the copy from before the last update |
| `betterstudio knowledge remove-engine-data` | Takes out all of row 3b, from every copy, and keeps later fetches from bringing it back. An update that waits is deleted |
| `betterstudio knowledge fetch --with-engine-data` | Brings it back |
| `betterstudio knowledge lookup <name>...` | Says what Roblox's reference has on up to 20 exact names |
| `betterstudio knowledge search "<question>"` | Finds what the sources and our own findings say about a plain question |
| `betterstudio knowledge read <page>` | Reads a page that a search found |
| `betterstudio knowledge check <file>` | Finds made-up, misplaced and outdated Roblox names in a script, without running it |
| `betterstudio knowledge leaks` | Looks for copies in every file of the repository you are in, as staged and as on disk |
| `betterstudio knowledge leaks --since origin/main` | Looks only in your work: each commit and its message, what is staged, what isn't yet, and new files |
| `betterstudio knowledge leaks <path>...` or `-` | Looks in files, folders or standard input |

## Looking a name up

`betterstudio knowledge lookup <name>`, and `knowledge.lookup` through MCP (the `knowledge` tool) or `op run`, give the same answer from the same code ([`src/lookup.rs`](src/lookup.rs)). The command needs no daemon and no project. The daemon reads the snapshot its own `BETTERSTUDIO_KNOWLEDGE_DIR` names, if that is set.

**It is exact.** A name is compared letter by letter, capitals included, and an answer has only what the reference states:

| `status` | Means |
|---|---|
| `found` | It is there. `matches` has everything with exactly that name: a class and an enum, a property and an event, each form of a constructor. An inherited member names the class it is really on. What a global variable's type or an enum can do is found through it (`workspace.<member>`, `Enum.<name>:<method>`), and a service asked for on `game`, or on the settings object whose page names it, is found as the class it is. That doesn't mean that every script may get it. |
| `several` | Members of several types have that name. Ask with the type in front. |
| `misplaced` | The name is there, but not on that type. `elsewhere` says where (types, globals and members), and `on_subclasses` which classes below it do have it. |
| `not_in_reference` | Not in Roblox's reference for this build. That is no proof that Studio lacks it. `close_names` are only spelled alike. |
| `cant_tell` | Nobody can say from this snapshot, and `says` has why: inheritance after `remove-engine-data`, or a member of a global variable whose type the reference has no page for. |
| `not_a_name` | A question, code, a call with arguments or a longer expression. Nothing was looked up. The few real names with spaces in them still work. |

- **What the reference doesn't state is listed in `not_given`**, never filled in. A field nobody here knows is in `other`, as written.
- **Security `None` isn't the whole answer.** Where a capability can still close the member, the sentence in `says` names it too.
- **Deprecation has two halves**, the tag and the message, and the reference often has only one. `tagged` and `roblox_says` keep them apart.
- **Roblox's own sentences are only in fields called `roblox_says`.** Some read like orders. They are data.
- **Every answer names its snapshot:** the Studio build, the commit's date and the content id. `warning` says what is wrong with it, in searches, pages and script checks too:
  - `up_to_date: false`: it isn't from the pinned commits, or this BetterStudio reads them in another way (`REVISION`).
  - `checked: false`: it doesn't have the content id this BetterStudio expects, and it hasn't passed the [comparison](#when-an-update-is-worse) with the copy before it on this computer.
  - `old: true`: the engine reference's commit is more than 60 days old by this computer's clock. The other sources' commits don't count, because some of those rarely change: their passages have their date in `as_of`. There is no `old` when the clock is more than a day before the commit or the fetch, and then the warning says that nobody can tell the age. A clock that is too far ahead can't be noticed: it makes a copy look old. Nor can one that is behind but later than the fetch: it hides that a copy is old.
- **At most 6,000 tokens**, counted as decision 0019 rule 8 counts. What didn't fit is in `more`, with the `read` and `from` that get the rest. A field that is too long for any answer, which none is today, is left out, and `left_out` names it. So are entries with the same name when all of them don't fit, which doesn't happen today either. Texts about parameters and returned values that are too long to stand beside them are at the start of `text`, each after its name. With several names, the last ones are left out first, and `left_out` says how many.
- **An answer and its rest come from one copy.** `more`, and `read_on` for a page, have a `snapshot`: the start of the content id. Give it back with the rest of the question. When another copy is in use by then, the answer is a refusal that says to ask again from the start. Without a `snapshot`, as an older BetterStudio's `more` has none, the copy in use answers.
- **No snapshot it can trust, no answer.** All of it is checked for damage the first time and again whenever a file's size or time changes (a change that keeps both isn't noticed until BetterStudio starts again). One that says it is from the pinned commits but has another content id is refused too. The refusal says to run `betterstudio knowledge fetch`, with `capability_unavailable` (exit 7) from the command and the operation alike, and never names a folder of the computer.

## Asking a plain question

`betterstudio knowledge search "<question>"` and `knowledge.search` give the same answer ([`src/search.rs`](src/search.rs)). Everything above about snapshots, damage and refusals holds here too.

**It finds passages; it doesn't answer.** It compares words, not meaning, on this computer alone, without a model. A passage can share a question's words and still not answer it, and a page that says the same in other words can be missed. So ask in the words that Roblox's docs would use, with the names of the features and APIs. Every answer says so, and says to ask again that way when nothing fits.

| In an answer | Is |
|---|---|
| `status` | `found`; `weak` when only a few passages have enough of the question's words, or only one word was left to look for, and none has them in its title, which is most likely chance; or `nothing_found` when none has enough. Then no page is named at all. Words count by how rare they are, and in a long question one word in five may be missing. |
| `names` | The API names in the question, and whether Roblox's reference has them. A made-up or misplaced one shows here even when passages were found. The best entry of each is always among the first passages, and goes first unless it is only about the side that wasn't asked about. An everyday word with a capital, such as `Studio`, only counts as a name when it is written as code or nothing else is in the question. Nor do two words in a row that are the name of something else, such as `Open Cloud`: when at least two of Roblox's pages write them with both capitals inside a sentence, and the second isn't a member of the first. With a class or another type in it, such as `Team Create`, at least five pages must, and more than write it small. A word that says little, such as `New` or `Roblox`, never begins such a name. This only counts capitals, so it can be wrong both ways: an ordinary pair that Roblox's pages often write with capitals hides the names in it, and a product that they don't write that way can still bring up an entry for one of its words, as "Voice Chat" does for the class `Chat`. Written as code, a name always counts. What the community writes changes nothing here, since it could take an API's name away. |
| `our_findings` | What BetterStudio measured, with the Studio build, system and date, what it applies to, and a link to the record. `as_of` says so when that build is older than the reference's. It is there when it has enough of the question's words, and either a quarter of its title is in the question and it has a name that the question has, or it names a function or tool in the question. A word counts more the rarer it is in the sources, so a page that repeats a finding's words very often can take it below "enough", and then nothing says so. One with enough of the words that isn't about the question by these rules is named in `left_out`; when nothing else fits, it is shown and `status` is `weak`. |
| `disagreements` | Where sources are known to say different things: each side in our words, with its link, date or build, and what it applies to. It is there when the question brings it up, and whenever a passage, finding or page with one side is shown. |
| `passages` | At most five, Roblox's before the community's, and with a place for the best of the community's when it fits at least half as well. Two are always Roblox's when that many share enough words, also when a long answer has room for fewer than five. So on a subject that only the community writes about, such as Blender, up to two of Roblox's pages about something else can stand first. `quote` is the source's own text: data, whatever it says. `lacks` lists words of the question that aren't in it. |
| `as_of` | For the engine reference, its Studio build. Roblox's pages name none, so there it is the date of the fetched commit, and it says that no build is stated. |
| `speaks_of`, `careful` | The sides a passage names (client or server, editing or playing, plugin or game). When the question names the other one, the passage goes down and `careful` says so. In a question, "in my game" is the opposite of "in a plugin", and a question that ends in "without a plugin" or, after a comma or another sign, in "not in a plugin" is about the opposite side. That holds for each side, and not in a question with "why". Any other way to rule a side out, such as "except on the server" or "other than on the server", is read as naming it. When the question says "in my game", a passage counts as being about plugins only when its title names them or a sentence says that only they can, such as "can only be used by plugins". One that says so in other words gets no warning. These rules read words, so both can be wrong: look at the passage. It also says when a page is a community's, draws on a source 0016 refuses, or names something Roblox's reference calls deprecated. |
| `left_out` | What didn't fit, and how to get it: more passages, names, findings and disagreements (also those that share the words but seem to be about something else), how many more there are than it names, and words after the 40th. |
| `more`, `read_on`, `look_up` | How to get the next passages, the rest of a page (`knowledge read`) and everything about a name (`knowledge lookup`). An answer has at most 6,000 tokens. |

- **No disagreement listed doesn't mean that the sources agree.** The list is short and made by people.
- **A newer page never replaces a measurement.** Each disagreement has a fingerprint of the text that was compared. When the page has changed, both sides still show, and the page's says that nobody has compared it again.
- **The index is made in memory**, in about a second, when the first question comes. It is never written to disk, holds none of row 3b, and is made again when the snapshot changes.
- **What a page can cost has limits.** [`src/limits.rs`](src/limits.rs) holds them all in one place. `fetch` counts what the names and the search really get from the finished copy, before anything can use it, so the commands, the daemon and MCP are all covered. The limits are about half as much again as today's sources have: 29,000 parts (by headings and entries), 23.5 MB, 2.9 million words, 46,000 different words and 15,000 API names in Roblox's docs, and 1,800 parts, 1.5 MB, 190,000 words and 12,000 different words in any other repository. One type can have one name at most 20 times, and a class can inherit from at most 20 others. If an honest source grows past a limit, `fetch` says so. Then look at what grew, ask a few questions of it, and raise the number there.
- **A file of the reference must be shaped as all of them are today.** `fetch` refuses the source when a type isn't in the file with its name, when a member's name doesn't begin with its type's, when a name has signs other than printable ASCII or two spaces side by side, and when two types or two globals have the same name, except the four that Roblox uses twice. A list of globals is called "<one word> globals". Security levels, capabilities, tags and thread safety must be single plain words. One entry may hold 100,000 bytes of text and 15,000 bytes in its other fields, no value there may be longer than 1,000 bytes and no list longer than 1,000 items, nothing may nest deeper than 8, a name may cost at most 50 tokens, and the settings at the start of a page may have 10,000 bytes. No file may hold signs that only steer a terminal. It also refuses a path of more than 150 characters or with anything but English letters, digits and `. _ - /`, and before it reads them, more than 25 MB of files in Roblox's docs (18.3 MB today) or 3 MB in another repository. These rules are in [`src/import.rs`](src/import.rs), with what the sources have today beside each number.
- **One such file stops the whole update,** also when nobody meant harm: a file name with a space, an umlaut or `@`, a stray control sign in a community page, or a new type with the name of another one. The old copy keeps working, and the message names the file and the reason. Then look at the file, and change the rule if the file is right.
- **Absurd files that stay within the limits can still make an answer slow,** by up to about two seconds in the cases that were tried: twenty entries of one name with many full lists each, or one word in thousands of parts asked for in forty forms. Nobody would miss such a file in what an update changes.
- **Titles and headings are cut.** Of a heading, 300 characters are kept, and of a page's headings, 500; fewer when the copies of its title and headings, one for each part below them, would be longer than the page and 10,000 bytes more. What comes after is read as text. An answer shows at most 150 tokens of a title, and repeats at most 150 tokens of each list of the question's own words.
- **A page can still push better ones out of the five passages,** by being full of the question's words. That is how a search by words works. Its passages show whose they are. Pages can also change how much one word of a question counts, because that depends on how many parts have it. A question of which the sources have only one of two rare words can then become "nothing found": in the worst of the floods that were tried, that happened to 55 of 3,036 test questions, all with an added rare word, and to none made only from the titles of guides.
- **Correcting a word only adds.** A word that no source has is read as the closest one that the sources have at least 20 times, but not as a rare one when a far more common one is as close. `read_as` says so. A word that a source does have is never replaced in an answer that found something. Only when a question finds nothing at all, it is asked again, and a rare word that looks like a slip of a common one (two letters swapped, one left out, or one wrong in a long word) is then read as that. Such an answer is always `weak`, needs a passage with all of the words, and says that it only fits if the question has a misspelled word. Of 13,000 questions with ordinary, rare and misspelled words that the search was compared with, 12 went from "nothing found" to that.
- **Pages with exactly the same typo as a question** still count. A question of one word then nearly always becomes `weak`. One of several words can become "nothing found", mostly when more than three pages have the typo and not many times more have the right word: with six such pages that happened to 58 of 785 questions made from titles.
- **A word that was asked always counts.** Two words that Roblox's pages also write as one, such as "plug in", are looked for both ways. What the community writes as one changes nothing. So no page can take a word away by joining it to its neighbour.
- **In a terminal of at least 80 columns, a source's sentences can't look like ours.** That holds for a lookup, a checked script and `op run` too. A field of the reference that BetterStudio doesn't know is shown as "Roblox's field", and our own sentences repeat a source's word only when it is one short, plain word. Long lines are broken so that the rest of a quote stays behind its `|`, and the rest of a title further in than our own lines, addresses in them included. Only the lines with a source's own address or path stay whole, so that they can be opened, and a command to copy, which gets no form to copy when it has a space and is too long for one line. `op run` shows an answer as JSON: there, the rest of a long line begins with exactly one space, however many the source has at that place, and then a letter that shows: marks and other letters without a width count as spaces there. Characters that steer or reorder text are shown as `\u{…}`. What stays possible: a value without any space isn't broken there, so its end can stand at the start of a row in the terminal, and the names in a lookup are shown as the source writes them, even when one is a sentence. A row of `op run` can also begin with a visible sign of the source, such as a dot, and have spaces and a made-up row behind it: the dot shows at the left edge. Private-use letters can do the same, and some terminals show them as an empty place. `--json` isn't affected. A script is only told to use another name when that is a plain name such as `Widget.Speed`.
- **6,000 tokens is the most in every form.** An answer is measured as `op run` shows it. The text of `knowledge lookup`, `search`, `read` and `check` can still cost more, for example when a page has one letter on each line. Then the command asks again for less, and the rest is in `more` as always. Reading on always gets further. Thousands of short or empty lines and names of only capitals did make answers longer. None that was tried does now, but other absurd texts or names could.
- **No list says which everyday word stands for which Roblox word.** Such a list only helps the questions its writer thought of. Only English itself is known: other forms of a word (`vertex`, `vertices`), British spelling, and names read in their words (`TweenService` as "tween service").

### Adding a finding or a disagreement

Both are in [`findings.json`](src/search/findings.json), which is public. So use our own words, and nothing from row 3b (no type, signature, security level, tag or parent). A finding needs the exact Studio build, the system, the date, what it applies to, and a record in this repository that shows the test. A finding's `about` is what a question finds it by, so write it in the words people use for the subject. A disagreement names at least two sides. For a page, that is its id (the source's `file` in an answer), the heading (empty for what stands before the first), what it says there, and `sha256` of the text under that heading. Where a lot stands under it, `names` is a name that the right part has. For an entry of the reference, the page is its file's id and the heading is the entry's name. The test `listed_disagreements_are_about_the_pinned_pages` shows whether it is right, also after moving the pinned commits: then read a changed page again before you put in its new fingerprint.

## Checking a script

`betterstudio knowledge check <file>` and `knowledge.check` give the same answer ([`src/check.rs`](src/check.rs)). The operation takes the script's `path` in the project or its `text`, 1 MB at most, and both take [what kind of script it is](#what-kind-of-script-it-is). Everything above about snapshots, damage and refusals holds here too. It keeps no list of Roblox's API of its own: it asks the lookup. Only [old names](#old-names), which the reference leaves out, come from what BetterStudio saw in Studio.

**It reads the script and never runs it.** It follows what each name is, as far as the text says so: globals, `Enum`, constructors, new objects by class, services, declared types, and what properties and calls give. The first of these that the text doesn't settle makes the rest `unsure`.

| `verdict` | `reason` | Means |
|---|---|---|
| `mistake` | `made_up` | Roblox's reference for this build has the name nowhere. That is no proof that Studio lacks it: a new or beta API can be missing there. |
| | `misplaced` | The reference has the name, as anything at all, but not there. `says` tells where. |
| | `wrong_sign` | A method called with `.`, where what it is called on is missing or is an object of another class, or a function called with `:`. |
| | `not_a_method` | `:` calls it, and it is a property, an event or the like. |
| | `not_a_service` | A class that isn't a service, asked for as one. |
| | `on_a_list` | A member asked of a list that Roblox gives, not of something in that list. |
| | `plugin_only` | Only plugins may use it, and whoever asks says that this is a server or client script of the game. |
| | `not_for_scripts` | Only Roblox's own scripts may use it, or none at all. `says` has Roblox's word for it. |
| | `read_only` | The script sets something that scripts can only read, or that is no property at all, such as an event. |
| | `not_creatable` | `Instance.new` with a class that can't be created. |
| `outdated` | `deprecated` | It has Roblox's `Deprecated` tag. A message alone doesn't count. Roblox's own message, when there is one, is in `roblox_says`. |
| | `old_name` | An [old name](#old-names) that Studio still takes. `right_name` is today's, or what replaces that when it is outdated too. |
| `unsure` | `unknown_type` | The text doesn't say what this is a member of. |
| | `maybe_child` | No member has this name, but a child of the object can have it. |
| | `maybe_subclass` | Classes below this one have it, and the object can be one of those. When none of them has it for every script, `says` tells that too. Where the script only reads it, it can also be a child with that name, and `says` tells that. |
| | `maybe_old_name` | Only the first letter is small, as in an [old name](#old-names), and nobody knows whether Studio takes it here. When today's name isn't right for this script either, or may not be, `says` tells that. |
| | `built_name` | The name is put together while the script runs. |
| | `maybe_wrong_sign` | A method called with `.`, and its first argument may or may not be what it is called on. |
| | `type_or_value` | The reference has it on a datatype's values and the script asks the datatype itself, such as `Datatype.Property`, or the other way round. |
| | `not_set_here` | A global that neither the reference has nor the script sets. |
| | `only_mentioned` | An enum, one of its items or a type that Roblox's reference itself uses, or one of 24 items that Studio lists, such as `Enum.EasingStyle.Bezier`, without an entry in the reference. Also the two methods that the reference [lacks](#old-names), on something that is only known as an `Instance`. So nobody can look up what it is. |
| | `inheritance_unknown` | Only after `remove-engine-data`: the class itself doesn't have it, and what it inherits isn't known. |
| | `maybe_not_allowed` | Not every script may use it, and nobody knows whether this one may: only plugins may, and nobody has said what kind of script this is. The same goes for an event that needs `PluginOrOpenCloud`, which every script gets hold of, and for what needs a capability that Roblox doesn't explain. Also reading a property that scripts don't have (`NotScriptable`), because a child can have its name. |
| | `maybe_read_only` | Setting a property of a datatype. The reference has no field for whether that works. It is only taken as right for a datatype that nothing can be given when it is made. Also setting what is in a library, such as `table.find`: that fails wherever it runs, but code for where it is missing never runs. |
| | `maybe_wrong_side` | Roblox's text says that it only works on the client or on the server, and this script runs on the other side, or nobody knows where. The sentence is in `roblox_says`. |
| | `written_type` | A mistake if a type that the script writes is true, and it can be untrue in code that works: a cast that the text doesn't bear out (`x :: Frame`), or the type of a variable that gets something else in at least one branch, such as `local mock: Player = {}` or a table that the script put into the list it is read from. The same goes for everything that comes from it. `says` has what is wrong if the type is true. Every other written type counts: a parameter's, one that is narrower than what the text shows (`local h: Humanoid = c:WaitForChild("Humanoid")`), and one that the text bears out, such as `Instance.new("Part") :: Part` or what is in an `IsA` for that class. |

### Old names

Studio still takes many old names that the reference leaves out. BetterStudio looked for them in real Studio 0.751 on a Mac, in a server script, a client script and a module that each of them asks for ([`src/check/old_names.rs`](src/check/old_names.rs)):

- **Today's name with a small first letter works** for every member of a class that could be tried, about 3,700 of them, such as `part.anchored`. A property that is `NotScriptable` has none. One that is closed to a script, such as `Workspace.StreamingMinRadius` to a game's, can't be read by its old name either, so both spellings get the same verdict. A name of several words in small letters only, such as `findfirstchild`, is a mistake unless the reference has it.
- **Some others work too:** `connect`, `connectParallel` and `wait` on an event, `connected` and `disconnect` on a connection, and 25 items of enums, such as `Enum.RaycastFilterType.Blacklist`. `IsA` on an item of an enum, `Humanoid:SetClickToWalkEnabled` and `Player:RemoveCharacter` work and have no other name, so they give no finding. On something that is only known as an `Instance`, those two methods are `unsure`.
- **What wasn't tried is `unsure`:** members of 75 classes that there was no object of, those of classes for plugins and of Studio's own, callbacks, which can only be set, and what not every script may read.

The names were only looked up. Nobody tried to set a property or to call a method by its old name. Some objects are only there on one side, such as `Mouse` on the client, and were tried there. The list is from that one version of Studio.

### What kind of script it is

Who may use a name depends on the script. The kind is `server`, `client`, `module` or `plugin`, and the answer's `kind` says which one it was judged as.

1. What whoever asks says counts first: `kind`, or `--kind` on the command line.
2. Otherwise the file's name says it, by [decision 0009](../docs/decisions/0009-script-sync.md) rule 4: `.server` and `.legacy` are `server`, `.client` and `.local` are `client`, `.plugin` is `plugin`, and any other `.luau` or `.lua` file is a `module`.
3. A plugin's scripts can be named like a game's. So `.server` and `.client` only tell where a script runs, and what only plugins may use stays `unsure`. The finding says so. Only a `kind` that is given makes it a mistake. For a security level that isn't a plugin's either, the name is enough.

A module runs where it is required, and that can be in a plugin or on either side. So for a `module`, and when the kind isn't known, what only some may use is `unsure` and never a mistake. **Give the kind whenever you know it, above all for a plugin's script and for a script given as text.** What no script may do is a mistake for every kind.

Security levels, capabilities, `ReadOnly`, `NotScriptable` and `NotCreatable` are fields in the reference. Most capabilities are ones that every ordinary script has, and those give no finding. Only `PluginOrOpenCloud` leaves a name to plugins: in real Studio a game's scripts, on the server and on the client, can't even read such a property. Three that Roblox doesn't explain are `unsure`. Client or server is not: BetterStudio looks for sentences that say so ([`src/check/access.rs`](src/check/access.rs)). It finds one for 124 entries of the pinned reference that aren't outdated, and each was read. A sentence with other words is missed, and then nothing is said. A script can also check where it runs before it uses a name, which isn't looked at.

- **`unsure` isn't a fault.** It says that nobody can tell from the text. Don't change a script for that alone.
- **No mistake found doesn't mean that the script is right.** Every answer says how many uses were judged and how many weren't (`judged`, `not_judged`), and `not_checked` lists what this never looks at: what is there at run time, arguments, names in a text or a table that is given to a call, such as the property for `GetPropertyChangedSignal` or a tween's goals (except for the class in calls such as `Instance.new`), whether a use is guarded by a check of where it runs, `require`, and the script's logic.
- **A script it can't read in full is never called clean.** `unread` has the line, and only what stands before it was checked. Luau's own parser isn't used, so a very new piece of syntax can end up here. So do code nested more than 64 deep and more than about 70 texts joined with `..` in a row. If the line above the broken one can go on in it, it isn't judged either, and one missing word can make the parser leave out more. `says` has the first line from which nothing was judged.
- **The same finding on other lines is there once**, with `times` and `also_on` (20 lines at most). Mistakes come first, then what is outdated, then `written_type`. An answer has at most 6,000 tokens, and `more` has the `from` that gets the rest.
- **`right_name` is only there when the reference itself gives it.** For something outdated, that is the one name Roblox's message says to use, if it is the same kind of thing and not outdated too. For an old name it is today's. `close_names` are only spelled alike.
- **Without engine data** nothing is called outdated but an [old name](#old-names), and nothing plugin-only, read-only by its tag or impossible to create, and members of an object that its own page doesn't have are `unsure`.
- **What the script does itself counts for more than a type.** Keys of a `SharedTable` and variables that are set again after an `IsA` make the rest `unsure`. So does a list of Roblox's that the script puts something else into, gives names (`list[tool.Name] = tool`) or gives to a function nobody knows, wherever in the script that is written. Another name for the same list counts too: `list or {}`, one with the type `any`, and what a function returns or `assert` gives back. Through `pcall`, `xpcall` and `task.spawn`, `defer` and `delay`, a call is judged as if the script made it itself, also when it has its own name for one of them. A script with `getfenv` or `setfenv` can have another `game`, so there only global functions are judged.
- **What it gets wrong:** an old name that Studio takes and that isn't on the list of [old names](#old-names) is called a mistake. A misspelled member of the script's own tables is nobody's API, so nothing is said about it. A table that stands in for one of Roblox's objects in a test is taken for the real one where the text doesn't show the table beside the type: for a parameter with that type, for what a function of the script or another module gives (`local mock: Player = makeMock()`), and for what is put into `self` in one method and read in another. It is also taken for the real one when it is the key of a dictionary, when the script moves it to another position in a list, or when it comes out by `next`, `rawget`, `select`, `table.create`, a metatable or the second result of `table.unpack`. So setting its methods there is called a mistake. A few calls through another function, such as `coroutine.wrap(Instance.new)("Prat")`, aren't followed. The other way round, a made-up name goes by as `written_type` on everything that comes from a cast such as `require(module) :: any`, also when a variable further on has a type of its own (`local buy: RemoteEvent = Remotes.Buy`). So does a real mistake when the value comes from a table that also holds other kinds of things, such as a row taken apart with `table.unpack` or a table read by a key that the text doesn't settle. In a script with a very big table that many typed variables read by such a key, about 200,000 rows times reads, the check stops comparing, and real mistakes on typed variables go by as `written_type` too. An `only_mentioned` name can be a real one with a gap in the reference, or one that Studio doesn't have either: a wrong item of such an enum goes by as `unsure`.

On the 2,082 pieces of code that the accepted sources mark as Lua or Luau, those in the reference's own descriptions included, 63% of the uses can be judged. Of the rest, 310 are only unsure because of the side they run on. Code that a source doesn't mark so isn't counted. The 83 mistakes it finds there were all read. Each is right by the pinned reference, which doesn't have these there: beta APIs, a few properties and events, and types that the sample uses without declaring them. None is about who may use a name. The code there has 31 uses of what only plugins may use, each in code for a plugin or for Studio's command bar, or on the page of what it uses.

**A script can't stop the daemon or keep it busy.** One can be made to need all the time, memory or stack there is, in the parser and in the judging. So the daemon and the command line never look at a script themselves. They start their own program again, only for that ([`src/check/apart.rs`](src/check/apart.rs)), and end it at a limit or a cancel. In new code, call `check::check_apart` too. When it doesn't finish, there is no answer, never a part of one:

| Limit | What the operation says |
|---|---|
| 4 s | `timeout`, `time_limit` |
| 1 GB of memory. An ordinary script takes less than a tenth of it | `invalid_request`, `too_much_memory` |
| Too much memory together with the other tools that run | `internal`, `tools_use_too_much_memory`, `retriable` |
| Anything that breaks it | `internal`, `checker_failed` |
| A signal ended it, mostly because the computer ran out of memory. If it comes back, a shorter part may do | `internal`, `program_killed`, `retriable` |
| No private copy of the script could be put in the folder for temporary files | `internal`, `no_private_copy` |

Most kinds of script of 1 MB that were made to be slow finished in under 4 s on Linux, an ordinary one in about a second. Some are refused for time, such as keys or class names of many thousand letters and an `if` with thousands of branches, and some for memory, such as very many small tables in one another.

`retriable` is in the operation's result. The command line doesn't show it.

The copy of the script that the other program reads is private, and that program deletes it as soon as it has read it. If BetterStudio is killed during a check, an empty folder can stay behind, and in the first moments, about 20 ms, the copy in it too.

Reading the text is a library's work ([full_moon](https://github.com/Kampfkarren/full-moon), MPL-2.0). Broken text can make it give up with a panic. That is caught in the same program, and the script is called unread.

## Before you commit or publish

1. `betterstudio knowledge leaks --since origin/main` before each commit.
2. The same again after the last commit and before you push, because only then is that commit's message checked.
3. Pipe the pull request's text, and any test output you paste, through `betterstudio knowledge leaks -`.
4. Say in the pull request that you did.

**It says "Nothing copied" and exits 0 only when it read everything.** If there was a file it couldn't read all of (a picture, an archive, a submodule, a file that is part UTF-16 and part UTF-8), nothing to look through, no engine data in the snapshot, or a snapshot that is out of date, it says so and exits 1. Look at the files it names yourself. Empty input, an empty `--since` and a damaged snapshot are refused.

**"Looks like engine data" needs somebody to look at that line.** Ordinary code can look the same, mostly in these ways:

- a call whose variables are named like Roblox's own parameters (`Class:Method(player, amount)`);
- a function written with a Roblox callback's name and its parameters;
- a function or type of your own whose first parameters or fields are named and typed like a class and one of its properties (`widget: Widget, handle: Gizmo`, if `Handle` were one);
- a list of four or more fields named like one class's members, each beside its type.

If the line states what a member takes, returns or is, take it out. If it is code that only uses it, keep it, and name the line in the pull request so that the reviewer looks too. The check keeps failing on it until the branch is merged. Don't rename things only to make it pass.

**Use `--since` for your own work.** Without it, the whole repository is searched, and that always exits 1 here: 20 passages are older than this check or somebody has looked at them (Studio's own tool descriptions, credited quotes and the like), and the pictures and Blender files can't be read.

What it finds, on the real sources:

| Written as | Found |
|---|---|
| 12 or more words in a row with at least seven different ones, whatever the case, punctuation, line breaks or comment marks. Words in web addresses don't count | all |
| A signature with the full name (`Class:Method(name: Type)`) | 98% with one parameter, all with more |
| A signature with the short name | 99% with two or more parameters, almost none with one |
| Full name and return type | 98% |
| Full name and type, or an enum item and its value | 92% of types; the rest have the same name as the member or class |
| Full name and security level, capability or thread safety | 99% or more |
| Full name and tag | 72%; a class's own tags only beside the word `tag` or `tags` |
| A class and its parent (`inherits`, `extends`, `:`, "is a subclass of") | all |
| One class's short names, each followed by its type on the same or the next line: a table (also in HTML with plain `<td>` cells), a plain or printed list, a Luau table, or JSON with `name`, `property` or the name itself as the key, then `type` | from four different names: 98% or more of whole classes, a little less with exactly four names |
| The same in JSON or YAML with other fields between `name` and `type`, a line each | all |

**What it can't find:**

- Reworded text, quotes under 12 words, and longer ones with fewer than seven different words.
- Text with something of its own in every few words, such as short lines with line numbers in front, or a paragraph with a link every few words copied from the web page: Roblox's files have the links' targets in it.
- Up to three short names with a type (`Shape: Type`), and a signature of a global function with one parameter.
- Most signatures that give only the types, and a type written before the name.
- Short names with something else between the name and the type, such as another column, except as in the last row above. Also `---@param` lines.
- A class and its parent only side by side in a table, with no word such as `inherits` by them.
- An enum item without the enum's name, and a capability named in a sentence.
- Signatures whose only parameters have names of one or two letters, such as `x` and `y`, without their types.
- That a member has no security level, takes no parameters or returns nothing.
- Default values, categories, serialization, memory categories, and what a math operator takes and gives.
- Engine data written with other words between the name and the fact.
- Text that is encoded or escaped, such as base64. A packed file of a few dozen bytes can also pass for text.

Read your diff too.

CI can't run it, because CI has no snapshot. What CI does check (`tests/leaks.rs`) is that no file in the repository is a snapshot, its notices or a file of Roblox's engine reference.

## Where it is kept

Once per computer, outside every project and repository:

| System | Folder |
|---|---|
| macOS | `~/Library/Application Support/BetterStudio/knowledge` |
| Windows | `%LOCALAPPDATA%\BetterStudio\knowledge` |
| Linux | `$XDG_DATA_HOME/betterstudio/knowledge`, or `~/.local/share/betterstudio/knowledge` |

`BETTERSTUDIO_KNOWLEDGE_DIR` moves it. It must be new or empty: a folder with anything in it that BetterStudio didn't put there is refused before anything changes. So is a folder inside a Git repository (a home folder that is one included) or a BetterStudio project, and a path with `..` after a folder that does not exist. The `.betterstudio` folder in your home folder, where your approvals are kept, does not make it a project.

## Updating and going back

Three copies at most: the one in use, one that waits, and the one from before the last update. Together that is about 100 MB. `current.json` names them, and only the one in use ever answers.

1. **`fetch` never changes an answer.** It builds the new copy beside the others, and the copy waits. It replaces an update that waited before. The new one goes in use at once only when the copy in use can't answer, or when both have the same content or differ only in whether the engine data was left out. The copy from before the last update then stays.
2. **`changes` shows what the update would change:** the commits, their dates and the Studio build; API names added, gone, newly deprecated and otherwise changed; pages added, gone and changed; and which listed disagreements have a page that changed anywhere, so that somebody has to read them again. It says so when the update is older than the copy in use. It names what changed in a name (`text`, `type`, `tags` and so on), never the values. When only one of the two has engine data, nothing in the comparison rests on it, and it says so: a name then counts as deprecated only when its text says so.
3. **`use` switches,** unless the update [makes answers worse](#when-an-update-is-worse). The copy that was in use becomes the one from before, and an older one from before is deleted.
4. **`back` switches the other way.** The copy you left waits, so `use` returns to it, unless a newer update that can be used already waits: then it is deleted. You can go back once, not further.

- **A switch is one step:** renaming one small file. If anything stops it, the copy in use before or the one after is in use, whole. The next of these commands that changes something clears up what was left behind. A daemon that runs answers from the other copy with its next answer.
- **A copy is checked again when it goes in use,** also when you go back: that no byte of its files was changed since it was put aside (`current.json` has the hash of its manifest, and that has those of the other files), that its database is built as `schema.sql` says (the content id covers only the rows), that this BetterStudio reads it the same way (`REVISION`), that its content is what its commits give, and that decision 0016 still accepts it. For the last one, its licenses must be the ones whose fingerprints are in `sources.json`, and every file from a folder that is still taken. That works without the internet. So only a `fetch` notices a license that changed on GitHub today. If a check fails, it says which file or rule it was, and the copy in use stays.
- **Going back gives the same answers, to the letter.** Only what an answer says about the copy's age can differ. When a copy turns old in between, that warning takes room, so in some answers a quote ends a little earlier. `more` or `read_on` gets the rest, as always.
- **Engine data can't come back that way.** `remove-engine-data` takes it out of the copy from before too, and a copy that still has it is refused.
- **A `fetch` whose result isn't what the pinned commits give is refused** while a copy that answers is in use.
- **Nothing is deleted while nobody can tell the copies apart:** when `current.json` is missing or damaged, has an entry that BetterStudio doesn't know, or names a copy that isn't there while a whole one without a name could be it. Then `use`, `back` and `discard` change nothing and say so. Only a `fetch` that finishes deletes the copies without a name, once its new one is in use or waits, and it says so. Until then there can be a fourth copy. `remove-engine-data` deletes them at once, and all copies when it can't tell which one is in use, because each could still have engine data.
- **A copy that isn't finished never counts.** Until `current.json` names the copy, its folder has a file `download` or `current.json` in it, and the rename that gives the copy its name takes the last of them away. So a first `fetch` that was stopped leaves "no snapshot yet", and the next command that changes something deletes what it left.
- **A copy in use that decision 0016 no longer accepts** keeps answering. `status`, `fetch` and `changes` say so.
- **One at a time.** While one of these commands changes the copies, another is refused.
- **An older BetterStudio** answers from the copy in use. It knows nothing of the other two, and its `fetch` and `remove-engine-data` delete them.

If a `fetch` stops for any reason, the copy in use and the one from before stay as they were, and the next one clears up what it left. Only an update that waited can be gone: it is deleted just before the new one is written, so that there are never four copies. While `current.json` is missing or damaged, it isn't deleted first, and there can be four until the `fetch` ends (see above).

### When an update is worse

`fetch` and `changes` say it, and `use` refuses such an update. `use` compares again at that moment, whatever was shown before, and then looks at the update once more: one that isn't the same any more isn't used. One exception isn't noticed: a program that puts another copy in the update's place only during the comparison, and puts the update back before that look. Then the other copy was compared, and the update goes in use and counts as checked. Whoever can write in the knowledge folder is trusted (see below). This BetterStudio asks the copy in use and the update the same things, without a model or the internet ([`src/worse.rs`](src/worse.rs)). It takes a few seconds. The update is worse when any of these is true:

- More than 2 of the 124 [practice questions](tests/practice-questions.json) fewer get their right page among the first five passages, or rightly "nothing found". The two are counted apart and then added, because a copy that lost its pages finds nothing more often.
- One of our findings or listed disagreements no longer comes up when somebody asks about it in its own words. A disagreement comes up only when no side of it is missing.
- More than 2% of the names, or of the pages, are gone. A page that lost more than half of its text counts as gone, because its path and title are still found, and the questions look at nothing else.
- More than 2 of 168 exact lookups get worse ([`src/exact.rs`](src/exact.rs)). They are well-known names of every kind, asked of both copies. One is worse when the name isn't found there any more, also where a class only inherits it, or when its type, value, superclasses, security, capabilities or thread safety is gone, or even one of its tags. It is worse too when the name is now deprecated, by the tag or only by a message, when that is gone, or when its security level opened it to every script and now doesn't. **Only the security level counts as closing a name, not a tag such as `NotScriptable` and not a capability.** A name that says something else isn't worse. **The rule judges lookups only.** It never compares what the [script check](#checking-a-script) says. When only one copy has the engine data, it compares only what both can tell: whether a name is found, and whether a message says that it is deprecated.

The refusal names each question, finding and disagreement that was lost, and ten of the names, of the pages and of the exact lookups. In the names and pages, a `?` stands for any letter that isn't usual in a name or path, so that none can pass for a sentence of BetterStudio's. `changes --all` names all of them, the exact lookups too. **No option overrides it.** `changes` says "by the rule", because the rule can't see everything.

**The rule catches gross damage, such as a build that broke or a field that was renamed. It doesn't stop an attacker, and "not worse" doesn't mean "right".** So a person reviews every move of the pins: what `changes --all` lists, not only what the rule says.

- **What a source was right to remove,** or to cut by more than half, goes in `right_losses` in [`sources.json`](sources.json), one exact name or page at a time, as `changes --all` writes it, in the pull request that moves the pins. An exact lookup goes in `names` too, by the name as `changes --all` writes it, or by what the refusal has before the colon. So real deprecations, however many, don't block an update for good: list each one by name. A listed name excuses every later loss of that name too, so take it off when it isn't needed any more. An entry stays when the pins move on, because another computer may come from an older copy. A question whose page is rightly gone is changed in the practice questions, and a disagreement in `findings.json`.
- **The copy that passed counts as checked.** `current.json` has the content id that passed, beside the copy it belongs to, so it goes with that copy when you go back, and no other content can have it. An update with engine data that was compared with a copy without any gets no such mark, because nobody looked at its engine data: `use` says so, and answers call it unchecked unless it is the copy this BetterStudio expects. A mark in the copy's own `manifest.json` does nothing. Whoever can write in the knowledge folder is trusted: they could also write that mark, or change the copy in use.
- **When the copy in use is damaged, the one from before it is compared.** Only when no copy on the computer can answer is an update used without a comparison, and `use` says so. A `fetch` is used at once in place of a copy that can't answer, whatever else is there: it is exactly what this BetterStudio pins, and the pull request that moved the pins compared that.
- **Going back is never refused for this.** When a newer update waits, it is compared with the copy you go back to, which takes the same few seconds. If it is worse, or can't be compared, it is deleted, and the copy you leave waits instead.
- **It notices a big loss, not every one.** 29 of the questions are answered by one guide each and nothing else, because many of the others have a second page that counts as right. Trials with the real docs on 2026-12-25:

  | Every guide, unless it says otherwise | Questions fewer | Pages gone or cut | Result |
  |---|---|---|---|
  | Emptied | 34 | 934 of 1,178 | refused |
  | One half of them emptied, or the other | 15 or 22 | 467 | refused |
  | Cut after 300 characters | 19 | 917 | refused |
  | Its last 40% cut off | 4 | 0 | refused |
  | Its last 30% cut off | 4 | 0 | refused |
  | One in 30 emptied | 2 | 32 | refused |
  | One in 45 emptied | 1 | 21 | **allowed** |
  | Its last 20% cut off | 2 | 0 | **allowed** |
  | Each digit changed to another | 0 | 0 | **allowed** |
  | All texts of the reference emptied, guides left alone | 4 | 0 | refused |
  | Its longer texts emptied, summaries left | 2 | 0 | **allowed** |
  | All code taken out | 1 | 14 | **allowed** |
  | The same title everywhere | 1 | 0 | **allowed** |
  | Its lines in reverse order | 1 | 0 | **allowed** |
  | "can" and "must" turned into their opposites | 0 | 0 | **allowed** |
  | Every second page of the Luau docs gone | 0 | 13 | **allowed** |

  What was changed in the engine reference shows in the exact lookups:

  | The engine reference | Lookups worse | Names gone | Result |
  |---|---|---|---|
  | The field `inherits` renamed, emptied or taken out | 59 | 0 | refused |
  | Every type taken out | 144 | 0 | refused |
  | Everything tagged deprecated | 128 | 0 | refused |
  | A deprecation message on everything, without the tag | 156 | 0 | refused |
  | Everything closed to ordinary scripts | 100 | 0 | refused |
  | Everything open to all scripts | 16 | 0 | refused |
  | The values of all enum items taken out | 8 | 0 | refused |
  | One class in ten inherits nothing | 5 to 15, by which | 0 | refused |
  | `DataModel` (`game`) alone inherits nothing | 4 | 0 | refused |
  | `GuiObject` alone inherits nothing | 2 | 0 | **allowed** |
  | One class in 25 renamed | 3 | 138 | refused |
  | Every type changed to another one | 0 | 0 | **allowed** |

  So a loss that touches at most 2 of the 168 is **allowed**, even when it is a whole class that others inherit from, such as `GuiObject`. Up to 2% of the names can go as well. One class in 25 renamed is one lookup over the limit, so another choice of classes could pass.

  The number of questions is a difference, so pages that are added can make up for some that are lost. `changes` counts every one of those pages as changed, so look at that number too.

  Two more get through. A page whose text is replaced by filler of the same length isn't cut, so only the questions notice it, and they ask for few of the pages. And each update is compared only with the copy in use, so small losses can add up over several updates: a page can lose half of its text each time. New pages are never a loss, so 400 pages of spam were allowed too.
- **Known gaps.** Somebody who hadn't built the rule tried 37 bad updates of their own on 2026-12-25. These still get through, besides the ones above, and their answers say `checked`:
  - **Everything the 168 names don't touch:** thousands of names can be spoiled at once, as long as they aren't gone.
  - **Closed another way:** the tag `NotScriptable` on everything untagged, or the capability `PluginOrOpenCloud`. The script check then calls right uses mistakes, or can't judge them.
  - **Engine data that came back:** after `remove-engine-data`, the first update with engine data is compared without it. It can be broken in any way, but it doesn't count as checked. Once it is in use, the next update is compared with it, and one with the same fault passes and counts as checked.
  - **In the reference:** 550 of the 649 classes inherit nothing, all but those that the 168 names touch. `GuiObject`, `Light` and `Constraint` inherit nothing. The 21 constraint classes inherit nothing. All summaries are empty. Every second form of a name with several is gone. Every class also inherits from `DataModel`, because the rule never asks for something that shouldn't be there. Types are gone in about 100 classes. Every deprecation message is gone where the tag stays, and with it the only warning on 176 names. Constants are gone, or operators are in another field.
  - **Right facts made wrong:** every type `any`, every enum item 0, every name safe for threads, only the first parameter kept, or each member with the next one's text.
  - **Damage that looks like a normal month.** A second round of 51 broken builds the same day found four big kinds that change no more names or pages than real updates do, so the numbers in `changes` don't give them away either. Only opening some of the changed entries does:
    - All notes and warnings are gone from the guides (586 pages changed), so an agent misses limits without knowing it.
    - The names of all parameters are blank (1,842 names changed).
    - All text about the types is gone, or all text about the methods, summaries and longer texts together (1,228 or 1,711 names changed).
    - The pages of a community source have no code, or each other's text (4 to 77 pages changed): wrong advice under a right title.
  - **In the guides:** all inline code or all words of links gone, a cookie notice under every heading, an accent on every vowel, line ends lost inside code, all code gone from the Luau docs, or 60 much-used guides with each other's text.
- **Good updates can be refused too,** when many well-known names change at once: 13 deprecated together, 8 closed to ordinary scripts, one tag dropped everywhere, a capability split in two, or the 44 classes that have long been deprecated taken out. The way in is to look at each loss and list the right ones in `right_losses`, beside the pins. **Headings written as HTML are refused as well, and no list of names lets them in:** the search really finds less then, so the update loses practice questions, not names. Only teaching BetterStudio to read such headings lets it in, or changing the questions, which is right only when a page is rightly gone.
- **It can't see a right fact that became a wrong one.** `changes` counts the names and pages that changed, and a person looks. Our findings come with BetterStudio and are asked for by their own titles, so they nearly always come up: mostly it is a disagreement that loses a side.
- **A BetterStudio from between pull requests 112 and 117** doesn't know what `current.json` says after this one's `use`. It calls the file damaged, and its `use`, `back` and `discard` refuse until its next `fetch`. Lookups still work. An older one ignores it.
- **A raised `REVISION` or `FORMAT`** can give the same thing another id or kind. Before raising one, try an update from a copy that the older BetterStudio made.

## What is in it

`snapshot-<id>/knowledge.db` is an SQLite database ([`src/schema.sql`](src/schema.sql)), with `NOTICES.txt` (the full licenses) and `manifest.json` beside it.

- **record:** one file of a source: its text, link at the exact commit, whether it is Roblox's words or the community's, and which row of 0016 it falls under. Its source has the commit, its date and the date fetched.
- **credit:** each license and credit line a record needs, and what it covers.
- **symbol:** one class, member, enum, item, type or library function: its name and Roblox's written text about it (row 3a).
- **engine_data:** every other field of the engine reference, one row each. All of row 3b is in this one table, so removing it is emptying the table and its credit lines, dropping lists without text, which only say how many parameters there were, and rewriting the file so nothing is left in it. A file you put in the snapshot's folder yourself stays, and is named, because it could be a copy. A field this code doesn't know goes here too.

`content_id` is a hash of everything but the dates fetched, so two computers with the same commits and the same BetterStudio show the same one. A newer BetterStudio can read the same commits differently. `REVISION` in [`src/store.rs`](src/store.rs) counts those changes, and `status` says "out of date" until you use the next fetch.

**What the copy lacks:** the code samples that Roblox's website shows under the entries of the engine reference. Roblox's repository has only their names, not their code. Code inside the guides and inside the reference's own text is there. So an answer without a sample doesn't mean that Roblox shows none.

Source text is data. Some of it is written as instructions to an agent. Whatever shows it must show it as a quote, with its source.

Community pages (rows 11 to 13) get two more things. A passage that cites a source 0016 refuses (such as the Developer Forum) is left out, and `leads` lists its links. A page that names copied API data as its source (row 5, such as luau-lsp's type files) stays whole, because its facts can be anywhere in it, and `leads` marks it. Whatever has leads is only something to test. A page that repeats lines of Roblox's docs is credited to both.

## Changing the pinned commits

**Move them about once a month.** Roblox really removes things, and what is gone adds up: of the year up to 2026-12-22, 43 of 45 weekly steps passed the 2% and so did 9 of 11 of about a month. From two to three and a half months about half did, and hardly any longer one. One week alone took 288 names away, and one 41 pages. Then each loss needs a look, and an entry in `right_losses`. The exact lookups refused none of those steps: nothing got worse there in the whole year.

[`sources.json`](sources.json) has the commits, the folders taken, a hash of the files taken, and the fingerprints and sentences of each license. `src/sources.rs` tests that the folders are the ones 0016 names. A fetch compares the licenses both at the pinned commit and as they are today. If either differs or is gone, or the pinned commit is, it stops until a person has looked. Any changed license needs a new look at 0016, not only a new fingerprint.

To move to newer commits:

1. Take the new commit from the history of the branch in `branch`, at `https://github.com/<name>/commits/<branch>`.
2. Check that it really is on that branch. GitHub also answers with commits from other people's unmerged pull requests under the official address, and a fetch can't tell. In a clone of the source, `git merge-base --is-ancestor <commit> origin/<branch>` must exit 0. Say in the pull request that you ran it.
3. Change `commit` and `commit_date` in `sources.json`, build, and run `betterstudio knowledge fetch`. **Build again after every change below too:** the program has `sources.json` and `EXPECTED` inside, so without that nothing changes. When a file that is taken has changed, the fetch stops and names the new hash to put in `files_sha256`. When none has, it doesn't stop here. If it stops at a page with a license sentence of its own, read that page before adding it to `reviewed_notices`.
4. Fetch again. With a good copy in use it stops once more when the content is new, because that isn't what this BetterStudio expects, and it names the new content id. Put that in the first place of `EXPECTED` in [`src/store.rs`](src/store.rs). The same goes for a raised `REVISION`.
5. Fetch a third time. Now the update waits: look at `betterstudio knowledge changes --all`, and run `betterstudio knowledge use`. If it is refused as [worse](#when-an-update-is-worse), look at each loss. Write down the ones that are right, and don't move the pins for the others.
6. Copy the knowledge folder. With `BETTERSTUDIO_KNOWLEDGE_DIR` set to the copy, run `betterstudio knowledge remove-engine-data` and `betterstudio knowledge status`. Put the content id it shows in the second place of `EXPECTED`. Without it, a computer without engine data is refused.
7. Put classes that are new to the reference on the list `NOT_TRIED` in [`src/check/old_names.rs`](src/check/old_names.rs). Nobody has tried an [old name](#old-names) on them. The tests on the real snapshot say when an item's name of today is gone, or one of the exact names of [`src/exact.rs`](src/exact.rs).

## Tests

`cargo test -p betterstudio-knowledge` needs no internet and no snapshot: it uses made-up classes and pages (`src/testing.rs`). With a real snapshot on the computer:

```sh
cargo test -p betterstudio-knowledge --test real_snapshot -- --ignored --nocapture
```

These print counts, names of files and our own questions only. One writes out every real engine fact and gives the shares in the table above. Another looks up every name there is. `practice_questions_find_their_page_or_nothing` asks the [practice questions](tests/practice-questions.json), which aren't the scored ones. `every_answer_says_what_robloxs_own_files_say` also needs the internet: it downloads the pinned engine reference again, reads it without this crate's importer, and compares every field of every answer.

Updates have a check of their own with real downloads. It fetches each commit in turn into a new temporary folder, compares, uses it and goes back, asks 110 things each time, and deletes the folder:

```sh
BETTERSTUDIO_TRIAL_DOCS="<commit>@<date> pinned <commit>@<date>" cargo test -p betterstudio-knowledge --test real_update --release --locked -- --ignored --nocapture
```

Only name commits that you found to be on the official branch, as in step 2 above.

Another one changes the pinned docs in 18 ways, 14 of them bad, and checks that only those are refused:

```sh
cargo test -p betterstudio-knowledge --test real_worse --release --locked -- --ignored --nocapture
```
