# The first gate of stage 2H: rules, fixed before it is scored

Written 2026-12-25 by the candidate's builder, who has not seen the hidden questions.

## Which code and which page count

- **The code is commit `34c1a85fbf82c74834853a402f977e7cde4e80f3`, folder `benchmarks/search-by-meaning/`.** It is in pull request 113 and never in `main`. Every hash is under "What is fixed".
- **This page counts**, as it is at the tip of pull request 113 or in `main`. The `RULES.md` in older commits, `795f0b1` included, was the same text as an older version of this page. It no longer counts. In the commit above, `RULES.md` only points here.

**When it freezes.** All of this is fixed from the moment the check of the questions (step 5 below) passes and stands in the scoring thread's report, with the questions' sha256. No search has been asked a hidden question by then. Until then only a fault that a review finds may change it. Afterwards nothing changes, and nothing is changed and tried again on the same questions. The changes so far, all before scoring:

| Commit | What changed |
|---|---|
| `ead2ef6` | The first version of this page |
| `2b62356` | The limit on lost `nothing_found`, and the control's part, both on the coordinator's word |
| `ecdee67` | The least likeness, from 0.50 to 0.54, on the coordinator's word |
| The commit after `34c1a85` | Review round 1: this section, "Which run decides", the check of the questions, and the exact steps. `candidate.py` and `score.py` are the same as in `795f0b1` |
| The one after `897950d` | Review round 2, words only: headings aren't used, two pages are left out, and two more steps for the scorer (the odd files before step 5, the second hash after the verdict) |

## The two sides

- **The word search:** exactly what `main` has at `553152f`. The trial's code only adds a hook that writes down which passages it found (`BETTERSTUDIO_TRIAL`), and answers are the same with and without it.
- **The candidate:** `candidate.py`, with all-MiniLM-L6-v2 in its 8-bit form. One candidate, one setting.

What the candidate does:

1. Its first two passages are the word search's first two. So an exact name still comes first.
2. The other three places go to the best of three lists joined by rank: the word search's own (weight 1), passages with any of the question's words (1), and the passages nearest to it by the model (2). One passage of a page.
3. Below a likeness of 0.54 for the nearest passage, it shows what the word search shows.
4. It never says `found` where the word search didn't. Where the word search found nothing, it says `weak`.
5. Where the question has a name that isn't in the reference, or is on another type, it changes nothing. Nor where it has a name and the word search shows no passage.

**One number was moved once, before anything was scored:** the least likeness, from 0.50 to 0.54, on the coordinator's word. The limit on lost `nothing_found` came after the candidate was set, and at 0.50 the candidate would probably have broken it. The new number was chosen on known questions only:

| Least likeness | As typed: gained of 60, `nothing_found` of 25 | As searched: gained of 60, `nothing_found` of 25 |
|---|---|---|
| 0.50, before | 10, 13 to 11 | 6, 7 to 4 |
| **0.54, now** | 9, 13 to 12 | 6, 7 to 6 |

None of the 60 is lost at either number. The other limits tried are in [known-questions.md](known-questions.md).

**When it was moved:** about 6:00 PM PT on 2026-12-24. A first version of the hidden questions existed by then, in a private folder that the builder was never given and has not opened. It has since been rewritten twice. The builder knew that the folder exists and, from a project note, how many questions the set had and how many repeated known ones or needed fixing, but not one question.

## Check 5, and how it is counted

100 everyday questions with an answer and 40 without, each in two wordings: as a person types it, and as an agent would search for it. A question is right when a page on its list is among the first five passages. The hidden set marks some accepted pages with headings. In this gate the page decides and the headings aren't used, the same for both sides. **In each of the two wordings** the candidate must:

- gain at least 10 questions of the 100 (right now, not right with the word search), and lose at most 1 for every 3 it gains;
- say `found` to at most 1 more of the 40 than the word search does;
- say `nothing_found` to at most 2 fewer of the 40 than the word search does.

It passes only when both wordings do. `score.py` counts it. A near miss is a miss.

The last line isn't in the stage's check 5. The coordinator added it before anything was scored, because by rule 4 the line above it can't fail: without it, a candidate that always shows something would lose nothing.

**The control** is the candidate without the model and without its limit: the word search's first two, then the same two word lists. It runs on the same hidden questions and is reported beside the candidate. **It decides nothing in the gate.** If it alone meets check 5's numbers, the record says so plainly, as a cheaper option for a later decision, and also whether it keeps to the limit on lost `nothing_found`.

## Which run decides

Decided by the coordinator on 2026-12-24 PT, before scoring:

- **The first complete run decides, whatever it says.** A run is complete when `score.py` has printed its verdict. Nobody runs it a second time to compare.
- **A run that crashes or stops before the end decides nothing.** None of its numbers are looked at for tuning. It is started again from the beginning, unchanged, in a new work folder. The report lists it, with where it stopped.
- **A page list found wrong after the run is reported and changes nothing.**

Nobody opens `sides.jsonl`, `word-answers.jsonl` or `word-hits.jsonl` before `score.py` has printed.

## Check 6

For every name in the reference that has a passage, 2,000 made up from them, and the made-up and misplaced ones in the known questions, the first passage is the same on both sides. `names.py` checks it. It was done on the trial and isn't part of the scoring. The record has the numbers and the exceptions.

## What is fixed

| What | sha256 |
|---|---|
| `candidate.py` | `f1d1f323fff67b71dbe59e37c842f3e1c481d52222a9c5ad119bf882db4234b5` |
| `score.py` | `642751cf2d6ce503d02e80d30475973f4464956e042d6e60349e091fc9621e6a` |
| `check_questions.py` | `e3ea3d6b822ae9c592f0614a51f79080c906a50d3cddc4a139e2ae09e0796705` |
| `run.sh` | `18ec3ef99d108fee850a97c76ee568903d4d749980a6bc3a0f37a4f12cfa32b9` |
| The model, `onnx/model_quantized.onnx` of `Xenova/all-MiniLM-L6-v2` at revision `751bff3` | `afdb6f1a0e45b715d0bb9b11772f032c399babd23bfc31fed1c170afc848bdb1` |
| Its `tokenizer.json` | `da0e79933b9ed51798a3ae27893d3c5fa4a201126cef75586296df9b4d2c62a0` |
| The snapshot's content id, which isn't a hash of a file | `3bc8a0e8d64f6bf4ab70826c43fa6c7c04a3f33658083934d955fab0c78fde33` |

The hash of the questions stands in one place only: the scoring thread's report.

## How to score it

On Linux with Python 3.13, `onnxruntime` 1.29.0, `numpy` 2.5.3 and `tokenizers` 0.23.3 (1.x doesn't work). Everything below that isn't code goes into new folders in `/tmp`, outside every repository. Run it all in one shell.

**1. The code**, in a clean checkout of its own:

```sh
git fetch origin 34c1a85fbf82c74834853a402f977e7cde4e80f3
git worktree add --detach /tmp/gate-code 34c1a85fbf82c74834853a402f977e7cde4e80f3
cd /tmp/gate-code
unset CARGO_TARGET_DIR
sha256sum benchmarks/search-by-meaning/*
cargo build --release --locked -p betterstudio-cli --bin betterstudio
cargo build --release --locked -p betterstudio-knowledge --example trial
```

**2. The model.** Hugging Face is blocked in a cloud thread, but an npm package has both files. `candidate.py` wants them side by side, and refuses any others:

```sh
mkdir /tmp/gate-package /tmp/gate-model
(cd /tmp/gate-package && npm pack kontexta-reranker-model@1.1.0 && tar xzf *.tgz)
from=/tmp/gate-package/package/models/Xenova/all-MiniLM-L6-v2
cp $from/tokenizer.json $from/onnx/model_quantized.onnx /tmp/gate-model/
```

**3. The snapshot**, and the passages that the search cuts it into:

```sh
export BETTERSTUDIO_KNOWLEDGE_DIR=/tmp/gate-snapshot
target/release/betterstudio knowledge fetch
mkdir /tmp/gate-pages
echo part | BETTERSTUDIO_TRIAL=/tmp/gate-pages target/release/examples/trial > /dev/null
```

**4. The questions.** In a new folder `/tmp/gate-questions`, write `questions.json` as `score.py` describes at its top, from the version that was checked last, and `without-answer.txt` with the 40 ids that have no answer, from the questions' own notes and not from `questions.json`. Page ids have the long form, such as `creator-docs:content/en-us/physics/units.md`. Eight pages are stored as copies of others and can never match, so list the original:

| Copy, `cc-blender-skill:plugin/skills/…/references/overview.md` | Original, `cc-blender-skill:knowledge/…/00-overview.md` |
|---|---|
| `blender-animation` | `09-animation` |
| `blender-cameras` | `08-cameras-composition` |
| `blender-export` | `14-import-export` |
| `blender-lighting` | `07-lighting` |
| `blender-materials` | `05-materials-shading` |
| `blender-modeling` | `01-modeling` |
| `blender-pro-workflow` | `16-pro-workflows` |
| `blender-rendering` | `11-rendering` |

Two accepted pages are BetterStudio's own docs, which the search doesn't hold. Exactly those two are left out of `questions.json`, and the report names them. The hidden set itself stays as it is.

Then look for two odd files that the check in step 5 lets through and that would stop the run later: one that begins with a byte order mark, and one with a wording of more than 1,000 characters. This prints `fine` or stops:

```sh
python3 - <<'END'
import json
read = open("/tmp/gate-questions/questions.json", "rb").read()
assert not read.startswith(b"\xef\xbb\xbf"), "it begins with a byte order mark"
long = [q["id"] for q in json.loads(read) if any(len(text) > 1000 for text in q["wordings"])]
assert not long, f"more than 1,000 characters: {long}"
print("fine")
END
```

Write the sha256 of `questions.json` into the report.

**5. The check of the questions**, before either search is asked anything:

```sh
python3 benchmarks/search-by-meaning/check_questions.py /tmp/gate-questions/questions.json \
    /tmp/gate-questions/without-answer.txt /tmp/gate-pages/passages.jsonl <sha256 from the report>
```

It wants exactly 100 questions with pages and 40 without, every id and wording once, every page in the passages, the 40 empty lists to be the intended ones, and the hash. Its output goes into the report. **When it passes, everything is frozen. If it fails, stop and score nothing.** The report says what was wrong, and the coordinator decides what happens. Neither search has answered a question yet, so a slip put right then hides nothing. The corrected file gets a new hash, and both hashes stay in the report.

**6. The run and the count.** The run reads every passage first, about 3 minutes, and refuses a work folder that isn't empty:

```sh
python3 benchmarks/search-by-meaning/score.py --texts /tmp/gate-questions/questions.json > /tmp/gate-questions/questions.txt
benchmarks/search-by-meaning/run.sh /tmp/gate-work /tmp/gate-model /tmp/gate-questions/questions.txt
cmp /tmp/gate-pages/passages.jsonl /tmp/gate-work/passages.jsonl
python3 benchmarks/search-by-meaning/score.py /tmp/gate-questions/questions.json /tmp/gate-work/sides.jsonl
sha256sum /tmp/gate-questions/questions.json
```

The last line shows that the file didn't change after the check: it must be the hash that is already in the report.

If `cmp` finds a difference, the check of the questions was done on other passages. That run has stopped before the end.

**7. The report** has, as printed: the commit of this page that was followed, the hashes of step 1, the hash of the questions before the check and again after the verdict, the check's output, everything `run.sh` prints (commit, changed files, processor, content id, that the folder was new, time and memory), and everything `score.py` prints, whatever it is. And every run that broke off. The processor matters because the 8-bit model gives slightly other numbers on another kind.

Then delete `/tmp/gate-*`: most of it is copies of Roblox's docs. `git worktree remove /tmp/gate-code` does the first.
