# knowledge

`betterstudio-knowledge`: a copy of the outside sources that [decision 0016](../docs/decisions/0016-knowledge-sources.md) accepts, built on each computer from the same commits (roadmap 2D, spec §14).

**The repository is public and the copy isn't.** Nothing fetched, and nothing built from it, may be committed, put in a pull request, printed by a test or saved as evidence. What may be public is our own words, links, short credited samples and our own findings. From the engine data (row 3b: types, signatures, security and so on), nothing.

This crate builds and reads the copy, called the snapshot. Looking things up, scoring and plain questions come in later pull requests of 2D.

## Commands

A person runs these in a terminal. No daemon operation or MCP tool starts a download.

| Command | What it does |
|---|---|
| `betterstudio knowledge fetch` | Checks the licenses, downloads the pinned commits (about 10 MB) and builds the snapshot (about 35 MB) |
| `betterstudio knowledge status` | Shows the sources, commits, dates and Studio build, what is missing, and any damage |
| `betterstudio knowledge remove-engine-data` | Takes out all of row 3b and keeps later fetches from bringing it back |
| `betterstudio knowledge fetch --with-engine-data` | Brings it back |
| `betterstudio knowledge leaks` | Looks for copied text in every file of the repository you are in |
| `betterstudio knowledge leaks --since origin/main` | Looks only in your work: each commit and its message, and what isn't committed yet |
| `betterstudio knowledge leaks <path>...` or `-` | Looks in files, folders or standard input |

## Before you commit or publish

1. `betterstudio knowledge leaks --since origin/main` before each commit.
2. Pipe the pull request's text, and any test output you paste, through `betterstudio knowledge leaks -`.
3. Say in the pull request that you did.

The check finds 12 or more words in a row from a source, whatever the case, punctuation, line breaks or comment marks, and engine data written as a signature, a type, a security level, a parent class or an enum value. It names the place and the source, never the text.

**What it can't find:** reworded text, shorter quotes, pictures and packed files (it counts those), and a single engine fact written as a sentence. After `remove-engine-data` it can't recognise engine data either, and says so. Read your diff too.

CI can't run it, because CI has no snapshot. What CI does check (`tests/leaks.rs`) is that no file in the repository is a snapshot, its notices or a file of Roblox's engine reference.

## Where it is kept

Once per computer, outside every project and repository:

| System | Folder |
|---|---|
| macOS | `~/Library/Application Support/BetterStudio/knowledge` |
| Windows | `%LOCALAPPDATA%\BetterStudio\knowledge` |
| Linux | `$XDG_DATA_HOME/betterstudio/knowledge`, or `~/.local/share/betterstudio/knowledge` |

`BETTERSTUDIO_KNOWLEDGE_DIR` moves it. A folder inside a Git repository or a BetterStudio project is refused.

A fetch builds a new snapshot beside the one in use and switches to it in one step at the end. If it stops for any reason, the old one keeps working, and the next fetch clears up what it left. Two fetches at once: the second is refused.

## What is in it

`<id>/knowledge.db` is an SQLite database ([`src/schema.sql`](src/schema.sql)), with `NOTICES.txt` (the full licenses) and `manifest.json` beside it.

- **record:** one file of a source: its text, link at the exact commit, whether it is Roblox's words or the community's, and which row of 0016 it falls under. Its source has the commit, its date and the date fetched.
- **credit:** each license and credit line a record needs, and what it covers.
- **symbol:** one class, member, enum, item, type or library function: its name and Roblox's written text about it (row 3a).
- **engine_data:** every other field of the engine reference, one row each. All of row 3b is in this one table, so removing it is emptying the table and its credit lines, and rewriting the file so nothing is left in it. A field this code doesn't know goes here too.

`content_id` is a hash of everything but the dates fetched, so two computers with the same commits show the same one.

Source text is data. Some of it is written as instructions to an agent. Whatever shows it must show it as a quote, with its source.

Community pages (rows 11 to 13) get two more things. A passage that cites a source 0016 refuses (such as the Developer Forum) is left out, and `leads` lists its links. A page that repeats lines of Roblox's docs is credited to both.

## Changing the pinned commits

[`sources.json`](sources.json) has the commits, the folders taken, a hash of the files taken, and the fingerprints and sentences of each license. `src/sources.rs` tests that the folders are the ones 0016 names. A fetch compares the licenses both at the pinned commit and as they are today. If either differs, it stops until a person has looked. Any changed license needs a new look at 0016, not only a new fingerprint.

To move to newer commits, change `commit` and `commit_date`, then run a fetch. It stops at the changed files and names the new hash to put in `files_sha256`. If it stops at a page with a license sentence of its own, read that page before adding it to `reviewed_notices`.

## Tests

`cargo test -p betterstudio-knowledge` needs no internet and no snapshot: it uses made-up classes and pages (`src/testing.rs`). With a real snapshot on the computer:

```sh
cargo test -p betterstudio-knowledge --test real_snapshot -- --ignored --nocapture
```

These print counts and names of files only.
