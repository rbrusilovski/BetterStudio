"""Check 6 of stage 2H: exact names still come first.

    python3 names.py list <work folder> [names.txt]   the names to ask, one on each line
    python3 names.py check <sides.jsonl>...           whether both sides begin with the same

The list has every name with a passage in the reference, then as many as 2,000 made up from them (a
real member of another type, a member with a letter doubled), then those of `names.txt`.
"""

import json
import random
import re
import sys
from pathlib import Path


def names(work):
    real = {}
    for line in open(Path(work) / "passages.jsonl", encoding="utf-8"):
        passage = json.loads(line)
        if passage["kind"] == "entry":
            real[passage["title"][0]] = None
    real = list(real)
    chance = random.Random(2)
    members = [m.groups() for m in (re.fullmatch(r"(\w+)([.:])(\w+)", name) for name in real) if m]
    made = {}
    while len(made) < 2000:
        (of, sign, member), (other, _, _) = chance.choice(members), chance.choice(members)
        if len(made) % 2:
            at = chance.randrange(len(member))
            name = f"{of}{sign}{member[:at]}{member[at]}{member[at:]}"
        else:
            name = f"{other}{sign}{member}"
        if name not in real:
            made[name] = None
    return real + list(made)


def main():
    if sys.argv[1] == "list":
        print("\n".join(names(sys.argv[2])))
        if len(sys.argv) > 3:
            print(Path(sys.argv[3]).read_text(encoding="utf-8").strip())
        return
    asked = same = passages = changed = 0
    different = []
    for path in sys.argv[2:]:
        for line in open(path, encoding="utf-8"):
            row = json.loads(line)
            asked += 1
            word, candidate = row["word"]["passages"], row["candidate"]["passages"]
            passages += bool(word)
            changed += word != candidate
            if word[:1] == candidate[:1]:
                same += 1
            else:
                different.append(row["question"])
    print(f"{asked} names, {passages} with a passage. The first is the same for {same}. "
          f"Further down, {changed} answers differ")
    print("different:", different[:20])
    sys.exit(bool(different))


if __name__ == "__main__":
    main()
