# 2H: how it ended

**Rik stopped the stage on 2026-12-25. Search by meaning isn't shipped, and no paid comparison was run.** It was built and reviewed in pull request 115, which is closed and not merged. None of the search is in `main`: the word search answers alone, as before. What stays there is this record, and what pull request 108 changed in the scorer: two full runs, two searches side by side, and how a reported side is marked.

## Why it stopped, and what it cost

**No reason was recorded.** Rik chose "Stop the stage here" on a card and typed nothing. The card put this in front of Rik:

- **Preparing a copy was over both limits on Rik's Mac** (M5): 128 to 142 s against 120, and 321 to 343 MB for the whole program against 300.
- **The free first gate passed only narrowly:** from 57 to 67 right of 100, as an agent searches. See [README.md](README.md).
- **Only the paid comparison would show whether an agent's answers get better.** It would have cost up to $40.

The coordinator had recommended running the comparison.

**What was paid:** $0.19 of a Claude plan, for one try of the scorer's marker on practice answers (pull request [108](https://github.com/rbrusilovski/BetterStudio/pull/108)). No other paid model call for this stage was found in the records. What the agents that built and reviewed it used isn't recorded, so it isn't in that number.

## What was built

Pull request [115](https://github.com/rbrusilovski/BetterStudio/pull/115), last commit `fcec7d783a0357c84e6c8770a429fd4edf459d4d`. `betterstudio knowledge fetch-model` downloads the model and has it read the snapshot. After that `knowledge search` also shows passages that say it in other words. Without the model it is the word search.

**It runs the model in plain Rust, not in ONNX Runtime as the trial did.** ONNX Runtime gives other numbers on other processors: with the trial's own code, 27 of 180 known questions got other passages or another order on GitHub's Mac than on Linux, and for 18 of them the passages themselves were others. The Rust version gives the same bits on all three systems. It needs no C++ library.

**So the first gate isn't proven for what was built.** Its numbers aren't those that were scored. On the 300 known questions:

| | Result |
|---|---|
| The trial's `candidate.py`, given the Rust version's numbers, against the built search | the same passages, order and status for **300 of 300** |
| The trial's own run against the built search | 53 of 300 have other passages or another order, 41 of them other passages. 1 has another status |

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
| 8. At most 300 MB more memory | Counted as **FAIL** on Rik's Mac | The whole program used 321 and 343 MB there. How much of that is *more* than without the model wasn't measured |
| 8. The rest on Rik's Mac | PASS | Turning it on and off, and the 23 checks with the real snapshot |
| 8. At most 1 second more for a question | PASS | At most 0.06 s more on Rik's Mac, and 0.12 s for the first question |
| 10. A person fetches the model, asking uses no internet, and without the model the words answer | PASS | Downloaded and checked by hash on GitHub's three systems. Tests with a missing, cut and changed file |
| 11. Same passages on macOS, Windows and Linux | PASS at `a3dea7e` | The same prepared file on GitHub's three systems, and the same answers to the 95 practice questions. **Not compared again at the last commit:** the model's numbers haven't changed since, but small rules for joining the passages have |
| 11. The same from the command line and MCP | PASS | A test compares them |
| 12. 2D's own checks and 2G's hostile pages, with it on | PASS | All 20 checks with the real snapshot, on Linux and on Rik's Mac, and the tests with hostile pages |
| 12. 2D's 100 scored questions, with it on | **NOT RUN** | Paid |
| Never `found` where the word search doesn't say it | PASS | 0 of the 300 known questions and 0 of the 8,089 names, and tests for the case the README warns of |

**Check 8, preparing 21,631 passages.** Memory is the whole program's, which is stricter than the limit of 300 MB *more*.

| Computer | Time, limit 120 s | Memory, limit 300 MB |
|---|---|---|
| Rik's Mac (Apple M5, on battery), at `fcec7d7` | **128.1 s**, then **142.2 s** | **343 MB**, then **321 MB** |
| Cloud computers, Linux, 4 cores | 186 s, and 156 s in the first review | 282 MB, and 281 MB |
| GitHub's Linux, two runs | 197 s and 123 s, with the download | not measured |
| GitHub's Mac | 325 s, with the download | not measured |
| GitHub's Windows | 543 s, with the download | not measured |

## Where the code stays

| What | Commit | How to get it |
|---|---|---|
| The built version | `fcec7d783a0357c84e6c8770a429fd4edf459d4d` | Branch `claude/project-thread-lvocee`, or `git fetch origin refs/pull/115/head` |
| The trial's code that was scored | `34c1a85fbf82c74834853a402f977e7cde4e80f3` | `git fetch origin refs/pull/113/head`. Its branch `claude/project-thread-7lypbx` was deleted when pull request 113 was merged |

## If somebody picks it up again

- **Prove it first.** The first gate has to be passed with the built version's numbers, and the paid comparison run. **A new first gate needs new hidden questions,** unless Rik decides otherwise: the 140 were used, and [the rules](first-gate-rules.md) say that nothing is changed and tried again on the same ones. All questions also have to fit the snapshot: today's were written against the commits pinned on 2026-12-25.
- **Preparing can probably be made faster with the same results.** Four ways, none built or measured: work out one repeated sum only once, use the `i8mm` instruction of newer Apple processors, use AVX-VNNI on newer PCs without AVX-512, or use more than 4 threads. The last one would take about 30 MB more for each thread.
- **Updates of the snapshot came after it.** `knowledge use` and `knowledge back` (pull request 112) have to prepare the copy again, as `fetch` does in pull request 115. The two change the same files, and git can't join them by itself.
- **One gap is known** when the knowledge folder is in a place where others can write. Pull request 115's text says what.
- **A part of the gain needs no model.** The control in [README.md](README.md) shows how much, and what it costs in honest "nothing found".
