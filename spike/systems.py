"""Temporary. The trial's own code on this computer against its answers on the scoring kind of
computer (Linux, x86-64 with AVX-512 VNNI). Prints counts only.

    systems.py <trial folder> <work folder> <model folder> <base.json>
    systems.py base <...>   writes base.json instead
"""
import json
import subprocess
import sys
import time
from pathlib import Path

write = sys.argv[1] == "base"
trial, work, model, base = map(Path, sys.argv[1 + write :])
sys.path.insert(0, str(trial / "benchmarks/search-by-meaning"))
import candidate as c  # noqa: E402
import numpy as np  # noqa: E402

asked = json.loads((Path(__file__).parent / "asked.json").read_text(encoding="utf-8"))
P = c.Passages(work / "passages.jsonl")
word = [json.loads(line) for line in open(work / "word-answers.jsonl", encoding="utf-8")]
hits = [json.loads(line)["hits"] for line in open(work / "word-hits.jsonl", encoding="utf-8")]
assert len(word) == len(hits) == len(asked)
M = c.Model(model)
if not (work / "vectors.npy").exists():
    start = time.time()
    np.save(work / "vectors.npy", M.vectors(P.texts()))
    print(f"{len(P.all)} passages in {time.time() - start:.0f} s")
    json.dump([e.ids for e in M.tokenizer.encode_batch(P.texts())], open(work / "tokens.json", "w"))
V = np.load(work / "vectors.npy")
got = []
for q, w, h in zip(asked, word, hits):
    alike = V @ M.vectors([q])[0]
    got.append([*c.answers(P, w, h, q, alike)["candidate"], float(alike[~P.ours].max())])
if write:
    base.write_text(json.dumps(got))
    sys.exit()
then = json.loads(base.read_text())
print(
    f"{len(asked)} questions: other passages for {sum(set(a[1]) != set(b[1]) for a, b in zip(got, then))}, "
    f"other passages or order for {sum(a[1] != b[1] for a, b in zip(got, then))}, "
    f"other status for {sum(a[0] != b[0] for a, b in zip(got, then))}. Likeness of the nearest: "
    f"at most {max(abs(a[2] - b[2]) for a, b in zip(got, then)):.4f} off"
)
