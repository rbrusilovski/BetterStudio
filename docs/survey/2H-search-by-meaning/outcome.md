# 2H: how it ended

**Rik stopped the stage on 2026-12-25. Search by meaning isn't shipped, and no paid comparison was run.** It was built and reviewed in pull request 115, which is closed and not merged. None of the search is in `main`: the word search answers alone, as before. What stays there is this record, and the scorer's part that compares two searches side by side (pull request 108).

What was known when Rik decided:

- **The first gate passed narrowly, and with other numbers than the built version has.** One gained answer fewer would have been a FAIL as typed. See [README.md](README.md).
- **Whether it helps an agent that answers was never measured.** That was the paid comparison, the second gate. It is NOT RUN.
- **It missed two limits on Rik's Mac,** the computer that counts for them: the time and the memory to prepare a copy.

## What was built

Pull request [115](https://github.com/rbrusilovski/BetterStudio/pull/115), last commit `fcec7d783a0357c84e6c8770a429fd4edf459d4d`. `betterstudio knowledge fetch-model` downloads the model and has it read the snapshot. After that `knowledge search` also shows passages that say it in other words. Without the model it is the word search.

**It runs the model in plain Rust, not in ONNX Runtime as the trial did.** ONNX Runtime gives other numbers on other processors: with the trial's own code, 27 of 180 known questions got other passages on GitHub's Mac than on Linux. The Rust version gives the same bits on all three systems. It needs no C++ library.

**So the first gate isn't proven for what was built.** Its numbers aren't those that were scored. On the 300 known questions:

| | Result |
|---|---|
| The trial's `candidate.py`, given the Rust version's numbers, against the built search | the same passages, order and status for **300 of 300** |
| The trial's own run against the built search | 53 of 300 have other passages, 1 another status |

The coordinator chose the Rust version, and the first row as the meaning of "the same as the candidate", in Rik's place. The hidden questions weren't asked again.

| Right page in the first five, known questions | Word search | Trial | Built |
|---|---|---|---|
| As typed, of 60 | 7 | 16 | 16 |
| As searched, of 60 | 52 | 58 | 59 |
| Practice, of 65 | 55 | 57 | 57 |
| `nothing_found` as typed, of 25 without an answer | 13 | 12 | 11 |

These questions were used to choose the candidate, so they flatter it.

## Checks

| Check | Result | Evidence |
|---|---|---|
| 5. First gate | PASS, narrowly, **with the trial's numbers only** | [README.md](README.md). NOT RUN with the built version |
| 6. Exact names first | PASS | 6,954 real names and 1,135 made-up or misplaced ones |
| 7. Second gate, paid | **NOT RUN** | Rik stopped the stage before it |
| 8. At most 150 MB to download | PASS | 23.7 MB |
| 8. At most 2 minutes to prepare a copy | **FAIL** | The next table |
| 8. At most 300 MB more memory | **FAIL** on Rik's Mac | The next table |
| 8. At most 1 second more for a question | PASS | At most 0.06 s more on Rik's Mac, and 0.12 s for the first question |
| 11. Same passages on macOS, Windows and Linux | PASS | The same prepared file and the same answers on GitHub's three systems, at `a3dea7e`. Later commits changed no number of the model |
| Never `found` where the word search doesn't say it | PASS | 0 of the 300 known questions and 0 of the 8,089 names, and tests for the case the README warns of |

**Check 8, preparing 21,631 passages.** Memory is the whole program's, which is stricter than "300 MB more". How much it uses without the model wasn't measured on Rik's Mac.

| Computer | Time, limit 120 s | Memory, limit 300 MB |
|---|---|---|
| Rik's Mac (Apple M5, on battery), at `fcec7d7` | **128.1 s**, then **142.2 s** | **343 MB**, then **321 MB** |
| Cloud computer, Linux, 4 cores | 186 s | 282 MB |
| GitHub's Linux, two runs | 197 s and 123 s, with the download | not measured |
| GitHub's Mac | 325 s, with the download | not measured |
| GitHub's Windows | 543 s, with the download | not measured |

## Where the code stays

| What | Commit | How to get it |
|---|---|---|
| The built version | `fcec7d783a0357c84e6c8770a429fd4edf459d4d` | Branch `claude/project-thread-lvocee`, or `git fetch origin refs/pull/115/head` |
| The trial's code that was scored | `34c1a85fbf82c74834853a402f977e7cde4e80f3` | `git fetch origin refs/pull/113/head`. Its branch `claude/project-thread-7lypbx` was deleted when pull request 113 was merged |

## If somebody picks it up again

- **Prove it first.** The first gate has to be passed with the built version's numbers, and the paid comparison run. Both need questions that fit the snapshot: today's were written against the commits pinned on 2026-12-25.
- **Preparing can be made faster without changing a result bit.** Three ways, none built: work out one repeated sum only once, use the `i8mm` instruction of newer Apple processors, or use more than 4 threads, at about 30 MB each. The last one makes the memory worse.
- **Updates of the snapshot came after it.** `knowledge use` and `knowledge back` (pull request 112) have to prepare the copy again, as `fetch` does in pull request 115. The two change the same files, and git can't join them by itself.
- **One gap is known** when the knowledge folder is in a place where others can write. Pull request 115's text says what.
- **A part of the gain needs no model.** The control in [README.md](README.md) shows how much, and what it costs in honest "nothing found".
