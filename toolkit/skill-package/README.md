# toolkit/skill-package

Reads and checks skill packages, a project's lock file and its own changes to skills (roadmap 2B). The format is [decision 0019](../../docs/decisions/0019-skill-package-and-lock.md) and its [format page](../../docs/survey/2B-skill-format/README.md). Nothing here installs, updates or runs a skill, writes a file, or uses the network: installing is [`skill-store`](../skill-store/README.md).

To check a package you are writing:

```sh
betterstudio skills check path/to/package
```

| For | Call | What you can rely on |
|---|---|---|
| A package in a folder | `Package::read_folder` | The form is right, it holds exactly the files it lists, and CRLF was read as LF |
| An installed copy | `Package::read_copy`, then `Pin::check` | The same, with every byte counted. `Pin::check` compares the checksum, and the ID and version in its own `skill.toml` |
| A package that is in the program itself | `Package::from_files` | As `read_copy`, without a folder |
| Which files of a copy changed | `changed_files` | Compares a folder with the list kept beside it, whatever is in the folder |
| A version that is new to the lock file | `Package::check` as well | Token limits, the entry page's headings, and the tools and operations it names. Never call it to refuse a version the lock file already names |
| What a person must hear about a version that isn't new | `Package::flaws`, `Package::undeclared` | All of what `check` would refuse, not only the first 20 |
| A lock file | `LockFile::parse` | Every value has its form. Any fault refuses the whole file. `LockFile::to_text` writes one, always the same way |
| A project's own changes to a skill | `Overrides::read`, then `check` for each version | The form is right, and one text at most fits each part of that version. `check` refuses if a text fits none |
| The token estimate | `tokens::count` | It can be too low |

- **Use the bytes in the `Package`,** not the files again. They are the ones that were checked.
- **An error never repeats what a package or lock file says,** only where it is wrong. The one exception is a file's path of the allowed form, marked as the package's own. A file with any other name is given by its number and the message says how to find it. Keep it so: `tests/bad_packages.rs` puts a marker in the bad values and names, and looks for it in every message.
- **A newer format always says "update BetterStudio",** whatever else is in the folder.
- **No limit of the form may go down.** What a new version must keep to is in `Package::check`, and can change.
- **Any file gets an answer,** however it is made, also on a small stack: `tests/deep_files.rs`. TOML is read on a thread of its own with a larger one, because the `toml` crate goes down a level for every table when it throws them away.
- **Memory:** a 64 KB `skill.toml` made to be costly takes at most about 42 MB while it is read, nearly all of it in the `toml` crate. `tests/memory.rs` measures it.
- **What it leaves to its callers:** reading the lock file inside the project, whether a person approved the package, whether skills fit together (needs, conflicts, circles), and keeping the list beside a copy that `changed_files` needs.
- **Someone who can write in the folder while it is read** can swap one of its folders for a link between the look and the reading. The text read is then checked like any other, so a copy that must match a checksum can't be fooled.

The fixtures are in [`fixtures/skills`](../../fixtures/skills/README.md). `src/unicode.rs` is Unicode 15.1's list of the characters a package may not hold. It stays at that version, because a newer one would let in a package that an older BetterStudio refuses.
