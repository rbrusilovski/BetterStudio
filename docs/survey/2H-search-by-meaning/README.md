# 2H: is search by meaning better than the word search?

**The stage was stopped on 2026-12-25, and nothing of it is shipped: see [outcome.md](outcome.md).** This page is the record of the cheap trial (pull request 2), as it stood before the search was built.

The candidate passed the first gate, narrowly. The second gate, with an agent that answers, is NOT RUN.

**Short answer: on hidden everyday questions, the word search joined with one small model finds more right pages, and it passed with little to spare.** As a person types them, 26 of 100 instead of 16. As an agent would search, 67 instead of 57. One question fewer gained as typed would have been a FAIL. Whether it helps an agent that answers isn't known yet.

## The first gate's result

Scored on 2026-12-25 by a separate thread, on 100 hidden everyday questions with an answer and 40 without, by the [rules fixed before](first-gate-rules.md). **The candidate: PASS, in both wordings.** It was the first complete run, so it decides. There was only one run, and none broke off.

| What the rules ask, in each wording | Limit | As typed | As searched |
|---|---|---|---|
| Right with the word search, of 100 | none | 16 | 57 |
| Right with the candidate, of 100 | none | 26 | 67 |
| Gained | at least 10 | **10**, met exactly | **11**, met |
| Lost | at most 1 for every 3 gained | 0, met | 1 (3 allowed), met |
| `found` on the 40 without an answer, word search to candidate | at most 1 more | 13 to 13, met | 19 to 19, met |
| `nothing_found` on the 40, word search to candidate | at most 2 fewer | 19 to 18, met | 9 to 8, met |
| Wording's result | all of them | **PASS** | **PASS** |

It passed with nothing to spare as typed: one gain fewer would have been a FAIL. As searched, two fewer would have. The line on `found` can't fail by the candidate's design.

**The control without a model. It decides nothing.**

| | Limit | As typed | As searched |
|---|---|---|---|
| Right, word search to control, of 100 | none | 16 to 37 | 57 to 62 |
| Gained | at least 10 | 21, met | 7, NOT met |
| Lost | at most 1 for every 3 gained | 0, met | 2 (2 allowed), met |
| `found` on the 40 | at most 1 more | 13 to 13, met | 19 to 19, met |
| `nothing_found` on the 40 | at most 2 fewer | 19 to 0, NOT met | 9 to 0, NOT met |

So the control alone isn't the cheaper option: it meets check 5's numbers only as typed, and it breaks the limit on lost `nothing_found` in both wordings.

**How to read the numbers:** the page decides, not the heading, the same for both sides. A wrong part of a right page counts as right, so all numbers can be higher than a count by heading would give.

| What was used | Value |
|---|---|
| Rules page, commit | `a6e3653389506bd4c35a2c20bdebef7bca2b0ce3` |
| Rules page, sha256 | `5eadbdc4752c023a90d5e5b715bdcdafd051e7ff43384192097c0065368baa86` |
| Code, commit | `34c1a85fbf82c74834853a402f977e7cde4e80f3` |
| `candidate.py` | `f1d1f323fff67b71dbe59e37c842f3e1c481d52222a9c5ad119bf882db4234b5` |
| `score.py` | `642751cf2d6ce503d02e80d30475973f4464956e042d6e60349e091fc9621e6a` |
| `check_questions.py` | `e3ea3d6b822ae9c592f0614a51f79080c906a50d3cddc4a139e2ae09e0796705` |
| `run.sh` | `18ec3ef99d108fee850a97c76ee568903d4d749980a6bc3a0f37a4f12cfa32b9` |
| `model_quantized.onnx` | `afdb6f1a0e45b715d0bb9b11772f032c399babd23bfc31fed1c170afc848bdb1` |
| `tokenizer.json` | `da0e79933b9ed51798a3ae27893d3c5fa4a201126cef75586296df9b4d2c62a0` |
| Snapshot's content id | `3bc8a0e8d64f6bf4ab70826c43fa6c7c04a3f33658083934d955fab0c78fde33` |
| The hidden set the file was made from | `29efbab1fafb0641bfe8714125b8285ccf926ec79f51cba9870655383a05414a` |
| `questions.json`, the same before the check and after the verdict | `e7b25afa1e559799c44df1a57d3b84144780f6f55bd94a9d22976c96860aadfd` |
| `without-answer.txt` | `796c54aff106819989d6516fe9a9b99639fe77fb1fb07b92950902eddab89870` |
| `sides.jsonl`, what both sides answered, deleted afterwards | `8edbedc3c99a5718cae9ece7c30071e49e5a0d66e7305d52055ce5b372eddd67` |

It ran in a cloud container: Ubuntu 24.04.5, x86_64, Intel Xeon at 2.30 GHz, 4 cores. No paid model or API call. An earlier `questions.json` (`1d4be48bf73bac051cb9ad6f89d1f192f4b7e225317255109e22b7d3db192f25`) had failed the check of the questions before the scoring began, and no search was asked anything then. Two accepted pages that the search doesn't hold are left out of the questions file, as the rules say. Both questions keep other pages.

## What was tried

The word search is `main` at `553152f`. The questions are known ones, for learning only: the 60 everyday and 25 unanswerable trial questions, each as typed and reworded for a search, and the 95 practice questions (65 with an answer). **I wrote the rewordings myself, after seeing which pages were expected**, and they are all in [known-questions.md](known-questions.md). The word search finds 52 of my 60; on fresh rewordings by agents who hadn't seen them it found 49 to 51 in 2D's reviews. So they are about as hard.

A question is right when a listed page is among the first five passages.

| No limit on what is shown | As typed, of 60 | As searched, of 60 | Practice, of 65 | Reading all 21,631 passages |
|---|---|---|---|---|
| The word search | 7 | 52 | 55 | nothing to read |
| Words only: the word search joined with passages that have any word of the question | 22 | 56 | 55 | nothing to read |
| potion-base-8M alone (a table of word vectors, 30 MB) | 14 | 44 | 52 | 6 s |
| all-MiniLM-L6-v2 alone (8-bit, 23 MB) | 27 | 55 | 59 | 131 to 166 s |
| bge-small-en-v1.5 alone (8-bit, 34 MB) | 26 | 56 | 57 | 357 s |
| potion joined to both word lists | 19 | 57 | 55 | |
| **MiniLM joined to both word lists** | **30** | **60** | **59** | |
| bge-small joined to both word lists | 26 | 59 | 59 | |
| ms-marco-MiniLM-L-6-v2 (8-bit, 23 MB) sorting the best 20 of the words' and of MiniLM's | 28 | 58 | 58 | as MiniLM, then 0.24 s a question |

Times are from a cloud computer with 4 cores and no graphics card. The weights' licenses, read on the authors' own pages: Apache-2.0 (both MiniLM), MIT (bge-small, potion).

What it shows:

- **Joining helps more than any model alone.** Alone, each model loses pages that the word search finds.
- **The larger model and the sorting one weren't better** than the small one. So the candidate is MiniLM.
- **Much of the gain isn't meaning.** The word search shows nothing when a passage lacks too many of the question's words. Joining it with plain matches on any word, without a model, already gives 22 instead of 7 as typed, and 56 instead of 52 as searched.
- **As typed, the model can't tell a question with an answer from one without.** Its nearest passage is about as near for both (a random pair is ordered right 53% of the time; 92% as searched). So every page it adds there costs some honest "nothing found".

About 130 settings of the joining and its limit were compared on these same questions. [known-questions.md](known-questions.md) lists them, with every limit tried. Most of the joined ones were within 3 questions of each other, which is also how much the 8-bit model moves by itself. So the numbers flatter the candidate a little.

## The candidate

The rules, the candidate and their hashes were fixed before the scoring: [first-gate-rules.md](first-gate-rules.md). The code is commit `34c1a85fbf82c74834853a402f977e7cde4e80f3` in pull request 113, and it isn't in `main`. Its candidate and its counting are the same files as in `795f0b1`, the commit that review round 1 looked at. With its honest limit on, on the same known questions:

| | Right, word search | Right, candidate | Gained | Lost | Right, without a model |
|---|---|---|---|---|---|
| As typed, 60 | 7 | 16 | 9 | 0 | 22 |
| As searched, 60 | 52 | 58 | 6 | 0 | 56 |
| Practice, 65 | 55 | 57 | 3 | 1 | 55 |

| Questions without an answer | `found`, word search and candidate | `nothing_found`, word search | `nothing_found`, candidate | `nothing_found`, without a model |
|---|---|---|---|---|
| As typed, 25 | 7 and 7 | 13 | 12 | 0 |
| As searched, 25 | 6 and 6 | 7 | 6 | 1 |
| Practice, 30 | 5 and 5 | 14 | 14 | 1 |

"Without a model" is the control in the rules. It has no limit, so it shows something for nearly every question. It was run on the hidden questions too and decides nothing.

**The gate also limits lost `nothing_found` to 2 of its 40 questions in each wording.** That rule came after the candidate was made and before any scoring.

**One number was moved once, before anything was scored:** the least likeness, from 0.50 to 0.54, on the coordinator's word. The limit on lost `nothing_found` came after the candidate was set, and at 0.50 the candidate would probably have broken it. The new number was chosen on known questions only:

| Least likeness | As typed: gained of 60, `nothing_found` of 25 | As searched: gained of 60, `nothing_found` of 25 |
|---|---|---|
| 0.50, before | 10, 13 to 11 | 6, 7 to 4 |
| **0.54, now** | 9, 13 to 12 | 6, 7 to 6 |

None of the 60 is lost at either number.

**When it was moved:** about 6:00 PM PT on 2026-12-24. A first version of the hidden questions existed by then, in a private folder that I was never given and haven't opened. It has since been rewritten twice. I knew that the folder exists and, from a project note, how many questions the set had and how many repeated known ones or needed fixing, but not one question.

**What we expected before the scoring:** as searched, my wordings and a reviewer's both gain 6 of 60, exactly the rate the gate asks for. So a fail there was about as likely as a pass. The reviewer also got all of the candidate's numbers on this page again, as typed, as searched and practice.

**"Never says `found`" is a promise that the product doesn't keep yet.** A passage that the candidate adds can belong to a disagreement we list. By today's rules the program would then say `found`, where the trial counts `weak`. That was so for 1 of the 50 known wordings without an answer. **Pull request 3 must build this rule and test it.** Otherwise the gate's count of `found` doesn't hold for the product.

## Checks

| Check | Result |
|---|---|
| 4. Rules fixed first | **PASS.** The rules, the candidate, the model and the hidden questions were fixed, each with a hash, before either search was asked a hidden question. Nothing was changed afterwards |
| 5. First gate | **PASS**, narrowly, in both wordings. Scored by a separate thread on hidden questions that the builder never saw |
| 6. Exact names first | **PASS** on the trial: 12,034 names (10,016 real, 2,000 made up from them, 18 questions with a made-up or misplaced name). The first passage is the same for all. Further down, 9,613 answers do differ: a bare name now brings up more passages than its entry. What this doesn't cover is under the table |
| 7. Second gate, paid | **NOT RUN.** Rik stopped the stage before it: [outcome.md](outcome.md) |
| 8. Fits on a computer | A first look, on 4 cloud cores. **NOT RUN** on Rik's Mac |
| 8, open | **Over the limit as measured:** 1.1 GB of memory while preparing against 300 MB more, and mostly 131 to 142 s against 2 minutes (131 s in the scored run, 114 s in a reviewer's). Both must be solved, and measured on Rik's Mac, before anything ships |
| Shipping, open | It needs ONNX Runtime, a C++ library, on every system. At the time of the trial nobody had built BetterStudio with it on Windows or macOS, or decided to take it on |
| 9. Losing written as carefully | What was tried, every count and the one run of the trial are on these pages. How the stage ended, and what it cost, is in [outcome.md](outcome.md) |

**Check 6, exactly what was asked:** each name in the reference in its full form, so 3,585 of the 10,016 begin with `Enum.`. After review round 1 I also asked those 3,585 without `Enum.`: all have the same first passage. It isn't the same everywhere:

- **Bare words that aren't a full name can get a passage where the word search shows none.** Of the 2,211 last parts of enum items asked alone, that is 1: `Roblox`. Of 1,001 made-up bare names, it is 5, such as `Vector3Start`. The candidate then says `weak` instead of `nothing_found`. No first passage was replaced by another one.
- **`names.py` doesn't compare `names` or lookups.** They are the same only because the trial copies `names` from the word search's answer and doesn't touch lookups. The product has to test both.

To repeat it, in the code's commit, with a work folder that has the passages (step 3 in the rules):

```sh
cd benchmarks/search-by-meaning
python3 names.py list <folder with passages.jsonl> > names.txt
./run.sh <new work folder> <model folder> names.txt
python3 names.py check <new work folder>/sides.jsonl
```

That is 12,016 names. The 18 questions with a made-up or misplaced name come from the known questions, and can be given to `names.py list` as a second file.

The word search's side is untouched: 470 answers from the trial's build and from a clean build of `553152f` were the same, byte for byte.

## What it would cost to ship

| | Limit | First look |
|---|---|---|
| Download | 150 MB | 24 MB for the model, and about 28 MB for the library that runs it |
| Preparing a copy | 2 minutes | 131 s, **over** on this computer. Rik's Mac is what counts, and it is NOT RUN |
| One question more | 1 s | 0.03 s, and about 0.1 s to load the model |
| Memory | 300 MB more | About 50 MB while asking. **While preparing, 1.1 GB as the trial is written, which is over, and open.** A sample with small batches took 210 MB, so it looks fixable |

- **It needs a large C++ library, ONNX Runtime (MIT), on every system.** The Rust-only way I tried, `tract` 0.22, added 16 MB and 147 packages, didn't load the 8-bit model as it is, and took 1 s for one long passage where ONNX Runtime takes 0.06 s with the same model. Preparing would take hours.
- Building with ONNX Runtime on Windows and macOS was **NOT RUN** in the trial. Later it built and ran on Linux, macOS and Windows, but gave other numbers on the Mac: [outcome.md](outcome.md).
- The 8-bit model gives slightly different numbers depending on what is read beside it, and probably between Intel and Apple processors. Check 11 asks for the same order everywhere, so that would have to be solved.

## Not looked at

The other hard cases of the stage are **NOT RUN**: opposites, a page stuffed to sit near everything, texts longer than the model reads (it reads the first 256 tokens), and everything about preparing safely. They belong to pull request 3.
