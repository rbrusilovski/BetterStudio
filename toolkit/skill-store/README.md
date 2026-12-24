# toolkit/skill-store

A project's skills: installs, updates, rolls back and removes them, says how each one is, and hands one out for use (roadmap 2B). The format is [decision 0019](../../docs/decisions/0019-skill-package-and-lock.md) and its [format page](../../docs/survey/2B-skill-format/README.md); reading packages is [`skill-package`](../skill-package/README.md).

| For | Call | What you can rely on |
|---|---|---|
| Every skill of the project | `Store::look` | Its state, why it can't be used, what it does without. Changes nothing |
| A skill to use | `Store::open` | The bytes that were just checked, of the skill and of every skill it requires, or a refusal. Every use starts with it |
| Starting a use | `Store::start_use` | The entry page as an agent gets it, and the use's ID. The use keeps its exact versions |
| Another page of a use | `Store::read_page` | The same checks again. Nothing is sent past the use's token limits |
| Running a tool for a use's skill | `Store::allow_tool`, `Store::count_call` | Only a tool that the skill declared, with all it needs and changes, in a version that fits. It runs nothing itself |
| What a use cost | `Store::report_use` | Each page that was sent and each tool that ran, with the tokens |
| The list in `AGENTS.md` | `Store::index`, `Store::write_index`, `Store::refresh_index` | Only what is between the two marker lines is ever changed. The same lock file gives the same list on every computer |
| Installing one that comes with BetterStudio | `Store::install` | Safe to give an agent: it takes an ID, never a folder |
| Installing one from a folder | `Store::install_approved` | **Only after a person saw what the package may do and said yes.** Never call it from an operation or an MCP tool |
| Updating skills that come with BetterStudio | `Store::update` | One or more in one step. The version before stays in the lock file as `previous` |
| Updating one from a folder | `Store::update_approved` | **Only after a person's yes,** like `install_approved`. It takes the version that the person was shown, and is refused if the project has another one by now. Without one it only checks |
| Going back | `Store::roll_back` | One or more in one step, to `previous`, byte for byte. Refused before anything changes if the earlier version can't be had in full |
| Removing one | `Store::remove` | Refused while another skill requires it. Skills in a circle don't count for each other, so a circle that Git merged can be undone |

## Where things are

| Path | What |
|---|---|
| `betterstudio.lock.json` | In the project, for Git: each skill's exact version and checksum |
| `.betterstudio/skills/<id>/<checksum>/` | In the project, not in Git: the copy. Beside it `<checksum>.sha256`, the list that names a changed file |
| `.betterstudio/skill-uses/<use ID>.json` | In the project, not in Git: a use, with its versions and what was sent |
| `AGENTS.md` | In the project, for Git: the list of skills, between two marker lines, once a person put it there |
| `betterstudio.overrides/<id>.toml` | In the project, for Git: the project's own changes to a skill. Only read here, never written |
| `~/.betterstudio/approved-skills.json` | What a person approved on this computer, by checksum |

## What makes a copy trusted

All three, each time it is read: the lock file names its checksum, its files give that checksum, and either this BetterStudio carries that same package or a person approved it here. Where the lock file says a skill came from is never a reason. Until then nothing the package says leaves this crate, only its ID, version and checksum, and the paths of changed files.

**Advice about a needed skill** comes from `plan.rs`. It adds skills and, where one is there in a version that doesn't fit, updates it first. It never removes one. `refusal` in `fit.rs` is the one check for both the command and every step advised, so the advice can't be less careful. Without a way, the message gives that check's refusal. A test follows the advice in hundreds of random projects, and tries everything where no way was found. It tries at most 10 changed skills and takes the first that fits, so it can miss a way, and says only that none was found.

**The project's own changes** are read by `skill-package` and checked against the version in `fit.rs`, for every look, use and change. `Store::open` gives them in `Opened.changes`: apply them there, never to the copy. If they don't fit, the skill stops, and an update or a rollback to that version is refused.

**What a person is asked about** is a dry run of `Store::install_approved`. Its `Done` has everything that is wrong: `flaws` a new version would be refused for, `stops`, `gaps` and `notes`. Show all of them. Never print the author's words next to ours without `sdk/cli/src/skill_text.rs`, which keeps them apart.

**A use** goes on with its own versions when the project changes. That only works while no old copy is removed, so whoever adds a clean-up must keep the copies that uses of the last 7 days name. Every word of ours or the project's goes before the author's in a page, and the last of ours says whose words follow. Never add one after them: an author could write the same, or hide it.

**A tool runs for a skill** only after `Store::allow_tool`, which checks the use's packages and then what the skill declared against the tool that is here. `Store::count_call` notes the call for the report afterwards. A note that fails must never take the tool's answer away.

**A copy that changed is never repaired silently.** The skill stops and names the files. Installing it again puts the good files back and keeps the changed ones in `.betterstudio/skills/<id>/changed-<uuid>/`. If someone changes a copy and its list so that they agree, the skill still stops. The message can then name the file only if BetterStudio carries the package.

## Stopping halfway

Copies are written first, under names nothing reads, and the lock file is replaced last, in one step. `tests/stops.rs` stops an install, an update, a rollback and a removal at every step, by killing it and by a full disk: the project then has either the old skills or the new ones, never something between, and the next try works.

- A file that another program holds open on Windows is waited for up to 1 s. Then nothing changes, and the message says so.
- Two changes to one project wait for each other, at most 10 s.
- If something else, such as Git, changes the lock file during a change, nothing is done and the message says to try again. It is looked at one last time just before it is replaced, and the instant between is covered too:
  - **On macOS and Linux** the new file and the old one are swapped in one step, and the one that came out is looked at. If it isn't the one we knew, they are swapped back, and what comes out then has to be ours. If it isn't, because the other program saved once more, or if swapping back fails, what it wrote is kept in `.betterstudio/skills/.kept-<uuid>`, and the message says where and that the file has to be looked at. It says that the lock file "was left as it is" only when that is so. The old file is looked at once more after 20 ms, for a program that is halfway through a save. What is left: being killed between the swap and the look, a program that opened the old file before and writes to it later than that, and a disk that can't swap, where the file is simply replaced.
  - **On Windows** no program can write into a lock file that is there in that instant: its write fails and isn't lost.
  - **A project's first lock file** is put in place in a way that never replaces one, on every system whose disk has hard links.
- A change in that instant can still be lost on Windows when:
  - another program puts a new file in its place, as Git does;
  - another program was in the way for the whole second we wait;
  - the disk replaces no open file, as many USB sticks don't. There, each change also takes about a second longer.
- **`AGENTS.md` is replaced in the same way,** after the lock file, and has the same gaps. If a change stops between the two, the list in it is old until the next change. Running the same install or update again puts it right too. The same removal or rollback is refused then, and says to run `betterstudio skills index --write`.
- What a stopped change leaves has a name that starts with `.new-`. Every name of ours beside the skills' folders starts with a dot, which no ID does. It is never read, and the next change removes it. Changed copies put aside and the copies of removed skills stay: nothing removes them yet.

## Adding a skill to BetterStudio

`RELEASED` in `src/shelf.rs` lists every released version, each with its files. It is empty until 2C. Never change or take away a released version: projects that use it would lose it.

## Adding a need

A tool's need that `needs()` in `core/src/ops/skills.rs` doesn't know counts as missing, so every skill with it would stop. A test there finds that. Give the need a check that starts no program, because every look at a project's skills makes it.

## Tests

`cargo test -p betterstudio-skill-store --locked`. The feature `test-support` is for tests only: it lets a test stop a change at a step and name a folder of packages that count as released.
