"""The one candidate of stage 2H's first gate: the word search joined with a small model.

It never changes what the word search says. It keeps the word search's first two passages, and
fills the other three places from three lists joined by rank: the word search's own, a plain word
list without its limit, and the model's. See RULES.md.
"""

import hashlib
import json
import re
import resource
import sqlite3
import sys
import time
from collections import defaultdict
from pathlib import Path

import numpy as np
import onnxruntime
from tokenizers import Tokenizer

# all-MiniLM-L6-v2, 8-bit, as Xenova exported it (revision 751bff3). Apache-2.0.
MODEL_SHA256 = "afdb6f1a0e45b715d0bb9b11772f032c399babd23bfc31fed1c170afc848bdb1"
TOKENIZER_SHA256 = "da0e79933b9ed51798a3ae27893d3c5fa4a201126cef75586296df9b4d2c62a0"
LONGEST = 256  # tokens of a text that the model reads; the rest is cut
LEAST_ALIKE = 0.54  # below this for the nearest passage, meaning adds nothing
KEPT = 2  # of the word search's first passages
SHOWN = 5
WEIGHTS = (1, 1, 2)  # word search, plain words, model
DEPTH = 100  # how far down each list counts
FLAT = 10  # rank r counts 1 / (FLAT + r)

# The words that the word search ignores, as at 553152f.
IGNORED = set(
    (
    "a about across actually after again all already also always am an and another any anyone "
    "are around as ask at be been before being best between both but by came can come comes "
    "correct correctly could did difference different do does doing done down during each "
    "easily either else ever every everyone example exist exists few find for from game games "
    "get gets getting give go good got had happen happens has have having he here how i if in "
    "into is it its just keep know later let lets like look looking lot made make makes "
    "making many may me might mine more most much must my need needs never new no nor not of "
    "off often old on once one ones only onto or other our out over own people per person "
    "please possible put puts really right roblox same see shall she should show showing "
    "shown shows simple so some someone something start still studio such take takes tell "
    "tells than that the their them then there these they thing things this those through to "
    "too under up us use used uses using very via want wants was way we were what when where "
    "whether which while who whom whose why will with without work working works would you "
    "your yours "
    ).split()
)


class Model:
    def __init__(self, folder):
        folder = Path(folder)
        for name, wanted in (("model_quantized.onnx", MODEL_SHA256), ("tokenizer.json", TOKENIZER_SHA256)):
            if hashlib.sha256((folder / name).read_bytes()).hexdigest() != wanted:
                sys.exit(f"{name} isn't the file that was fixed")
        self.tokenizer = Tokenizer.from_file(str(folder / "tokenizer.json"))
        self.tokenizer.enable_truncation(LONGEST)
        self.tokenizer.no_padding()
        self.session = onnxruntime.InferenceSession(
            str(folder / "model_quantized.onnx"), providers=["CPUExecutionProvider"]
        )

    def vectors(self, texts, batch=8):
        read = self.tokenizer.encode_batch(texts)
        by_length = sorted(range(len(texts)), key=lambda i: len(read[i].ids))
        out = np.zeros((len(texts), 384), np.float32)
        for start in range(0, len(texts), batch):
            some = by_length[start : start + batch]
            longest = max(len(read[i].ids) for i in some)
            ids = np.zeros((len(some), longest), np.int64)
            mask = np.zeros_like(ids)
            for row, i in enumerate(some):
                ids[row, : len(read[i].ids)] = read[i].ids
                mask[row, : len(read[i].ids)] = 1
            given = {"input_ids": ids, "attention_mask": mask, "token_type_ids": np.zeros_like(ids)}
            states = self.session.run(None, given)[0]
            mean = (states * mask[..., None]).sum(1) / mask.sum(1, keepdims=True)
            out[some] = mean / np.linalg.norm(mean, axis=1, keepdims=True)
        return out


class Passages:
    def __init__(self, path):
        self.all = [json.loads(line) for line in open(path, encoding="utf-8")]
        self.ours = np.array([p["kind"] in ("finding", "disagreement") for p in self.all])
        self.db = sqlite3.connect(":memory:")
        self.db.execute("CREATE VIRTUAL TABLE f USING fts5(title, body, tokenize='porter unicode61')")
        rows = ((i, " > ".join(p["title"]), p["text"]) for i, p in enumerate(self.all))
        self.db.executemany("INSERT INTO f(rowid, title, body) VALUES (?, ?, ?)", rows)

    def texts(self):
        return [" > ".join(p["title"]) + "\n" + p["text"] for p in self.all]

    def with_any_word(self, question):
        words = re.findall(r"\w+", re.sub(r"['’]\w+", "", question.lower()))
        words = [w for w in dict.fromkeys(words) if w not in IGNORED and len(w) > 1]
        if not words:
            return []
        found = self.db.execute(
            "SELECT rowid FROM f WHERE f MATCH ? ORDER BY bm25(f, 3.0, 1.0), rowid LIMIT 300",
            (" OR ".join(f'"{w}"' for w in words),),
        )
        return [at for (at,) in found if not self.ours[at]]


def joined(lists, weights):
    score = defaultdict(float)
    for ranked, weight in zip(lists, weights):
        for rank, at in enumerate(ranked[:DEPTH]):
            score[at] += weight / (FLAT + rank)
    return sorted(score, key=lambda at: (-score[at], at))


def places(passages, kept, ranked, room):
    """`kept`, and then the best of `ranked`, one of a page. What is new stands Roblox's first."""
    chosen = list(kept)
    pages = {passages.all[at]["page"] for at in kept}
    for at in ranked:
        if len(chosen) >= room:
            break
        if passages.all[at]["page"] not in pages:
            pages.add(passages.all[at]["page"])
            chosen.append(at)
    new = sorted(chosen[len(kept) :], key=lambda at: passages.all[at]["words"] != "roblox")
    return list(kept) + new


def answers(passages, word, hits, question, alike):
    """What each side shows: the word search, the candidate, and the control without a model.

    `word` is the word search's own answer and `hits` all its passages, best first.
    """
    hits = [at for at in hits if not passages.ours[at]]
    shown = len(word.get("passages", []))
    sides = {"word": (word["status"], hits[:shown])}
    # A made-up or misplaced name: nothing may be put beside it. A real name with nothing else is
    # answered already.
    names = word.get("names", [])
    if any(name["status"] not in ("found", "several") for name in names) or (names and not shown):
        return {**sides, "candidate": sides["word"], "control": sides["word"]}
    # Where the word search had no room for five, nobody has.
    room = shown if shown < min(SHOWN, len(hits)) else SHOWN
    status = "weak" if word["status"] == "nothing_found" else word["status"]
    words = passages.with_any_word(question)
    nearest = [int(at) for at in np.argsort(-alike, kind="stable")[:300] if not passages.ours[at]]
    sides["candidate"] = sides["control"] = sides["word"]
    if nearest and alike[nearest[0]] >= LEAST_ALIKE:
        ranked = joined((hits, words, nearest), WEIGHTS)
        sides["candidate"] = (status, places(passages, hits[: min(KEPT, shown)], ranked, room))
    if words:
        ranked = joined((hits, words), WEIGHTS[:2])
        sides["control"] = (status, places(passages, hits[: min(KEPT, shown)], ranked, room))
    return sides


def prepare(model, passages, path):
    start = time.time()
    vectors = model.vectors(passages.texts())
    np.save(path, vectors)
    print(f"{len(vectors)} passages read by the model in {time.time() - start:.0f} s, "
          f"{vectors.nbytes / 1e6:.0f} MB")


def main():
    # work folder, model folder, questions, one on each line
    work, model, questions = Path(sys.argv[1]), Model(sys.argv[2]), sys.argv[3]
    passages = Passages(work / "passages.jsonl")
    if not (work / "vectors.npy").exists():
        prepare(model, passages, work / "vectors.npy")
    vectors = np.load(work / "vectors.npy")
    if len(vectors) != len(passages.all):
        sys.exit("vectors.npy is for other passages: delete it")
    asked = Path(questions).read_text(encoding="utf-8").splitlines()
    word = [json.loads(line) for line in open(work / "word-answers.jsonl", encoding="utf-8")]
    traced = [json.loads(line) for line in open(work / "word-hits.jsonl", encoding="utf-8")]
    if [t["question"] for t in traced] != asked or len(word) != len(asked):
        sys.exit("the word search's files are for other questions")
    slowest = 0.0
    with open(work / "sides.jsonl", "w", encoding="utf-8") as out:
        for question, answer, trace in zip(asked, word, traced):
            start = time.time()
            alike = vectors @ model.vectors([question])[0]
            sides = answers(passages, answer, trace["hits"], question, alike)
            slowest = max(slowest, time.time() - start)
            shown = {
                side: {
                    "status": status,
                    "passages": [
                        [passages.all[at]["page"], " > ".join(passages.all[at]["title"])] for at in some
                    ],
                }
                for side, (status, some) in sides.items()
            }
            out.write(json.dumps({"question": question, "names": len(answer.get("names", [])), **shown}) + "\n")
    memory = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    print(f"{len(asked)} questions, slowest {slowest:.2f} s, most memory {memory / 1024:.0f} MB")


if __name__ == "__main__":
    main()
