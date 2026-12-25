# The first gate of stage 2H: rules, fixed before it is scored

Written 2026-12-25 by the candidate's builder, who has not seen the hidden questions. The limit on lost `nothing_found` and the control's part were settled the same day, before scoring. From the commit that adds this file on, nothing here and nothing in this folder changes until the gate is scored, and nothing is changed afterwards and tried again on the same questions.

## The two sides

- **The word search:** exactly what `main` has at `553152f`. This branch only adds a hook that writes down which passages it found (`BETTERSTUDIO_TRIAL`), and answers are the same with and without it.
- **The candidate:** `candidate.py`, with all-MiniLM-L6-v2 in its 8-bit form. One candidate, one setting, one run.

What the candidate does:

1. Its first two passages are the word search's first two. So an exact name still comes first.
2. The other three places go to the best of three lists joined by rank: the word search's own (weight 1), passages with any of the question's words (1), and the passages nearest to it by the model (2). One passage of a page.
3. Below a likeness of 0.54 for the nearest passage, it shows what the word search shows.
4. It never says `found` where the word search didn't. Where the word search found nothing, it says `weak`.
5. Where the question has a name that isn't in the reference, or is on another type, it changes nothing. Nor where it has a name and the word search shows no passage.

**One number was moved once, before anything was scored:** the least likeness, from 0.50 to 0.54, on 2026-12-25, on the coordinator's word. The limit on lost `nothing_found` came after the candidate was set, and at 0.50 the candidate would probably have broken it. The new number was chosen on known questions only:

| Least likeness | As typed: gained of 60, `nothing_found` of 25 | As searched: gained of 60, `nothing_found` of 25 |
|---|---|---|
| 0.50, before | 10, 13 to 11 | 6, 7 to 4 |
| **0.54, now** | 9, 13 to 12 | 6, 7 to 6 |

None of the 60 is lost at either number.

## Check 5, and how it is counted

100 everyday questions with an answer and 40 without, each in two wordings: as a person types it, and as an agent would search for it. A question is right when a page on its list is among the first five passages. **In each of the two wordings** the candidate must:

- gain at least 10 questions of the 100 (right now, not right with the word search), and lose at most 1 for every 3 it gains;
- say `found` to at most 1 more of the 40 than the word search does;
- say `nothing_found` to at most 2 fewer of the 40 than the word search does.

It passes only when both wordings do. `score.py` counts it. A near miss is a miss.

The last line isn't in the stage's check 5. The coordinator added it on 2026-12-25, before anything was scored and before the hidden questions were ready, because by rule 4 the line above it can't fail: without it, a candidate that always shows something would lose nothing.

**The control** is the candidate without the model and without its limit: the word search's first two, then the same two word lists. It runs on the same hidden questions and is reported beside the candidate. **It decides nothing in the gate.** If it alone meets check 5's numbers, the record says so plainly, as a cheaper option for a later decision, and also whether it keeps to the limit on lost `nothing_found`.

## Check 6

For every name in the reference that has a passage, 2,000 made up from them, and the made-up and misplaced ones in the known questions, the first passage and `names` are the same on both sides. `names.py` checks it.

## What is fixed

| What | sha256 |
|---|---|
| `candidate.py` | `f1d1f323fff67b71dbe59e37c842f3e1c481d52222a9c5ad119bf882db4234b5` |
| `score.py` | `642751cf2d6ce503d02e80d30475973f4464956e042d6e60349e091fc9621e6a` |
| The model, `onnx/model_quantized.onnx` of `Xenova/all-MiniLM-L6-v2` at revision `751bff3` | `afdb6f1a0e45b715d0bb9b11772f032c399babd23bfc31fed1c170afc848bdb1` |
| Its `tokenizer.json` | `da0e79933b9ed51798a3ae27893d3c5fa4a201126cef75586296df9b4d2c62a0` |
| The snapshot's content id | `3bc8a0e8d64f6bf4ab70826c43fa6c7c04a3f33658083934d955fab0c78fde33` |
| The hidden questions | **Whoever scores writes their sha256 here or in the report before the run** |

## How to score it

On Linux with Python 3.13, `onnxruntime` 1.29.0, `numpy` 2.5.3 and `tokenizers` 0.23.3.

1. Get the two model files. In a cloud thread, where Hugging Face is blocked, they are in the npm package `kontexta-reranker-model` 1.1.0, under `models/Xenova/all-MiniLM-L6-v2/`. `candidate.py` refuses any others.
2. Write the hidden questions as `score.py` describes at its top, outside the repository, and write down the file's sha256 before the run. It must be the hash of the questions as last checked, not of an earlier version.
3. Fetch a snapshot into a new folder in `/tmp` named by `BETTERSTUDIO_KNOWLEDGE_DIR`.
4. `python3 score.py --texts questions.json > questions.txt`
5. `./run.sh <new work folder> <model folder> questions.txt`. The first run reads every passage, about 3 minutes.
6. `python3 score.py questions.json <work folder>/sides.jsonl`

Report what it prints, whatever it is, and every run. Delete the work folder and the snapshot: both are copies of Roblox's docs.
