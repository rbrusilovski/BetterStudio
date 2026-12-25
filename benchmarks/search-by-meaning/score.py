"""Check 5 of stage 2H: counts what `candidate.py` wrote against the pages that would do.

    python3 score.py <questions.json> <sides.jsonl>

`questions.json` is a list of {"id", "wordings": [as typed, as an agent searches], "pages"}. A page
is an id such as `creator-docs:content/en-us/physics/units.md`. No pages: the sources can't answer
it. `--texts <questions.json>` writes the questions as `candidate.py` wants them, all of the first
wording and then all of the second.
"""

import json
import sys

WORDINGS = ("as typed", "as searched")


def right(side, pages):
    return any(page in pages for page, _ in side["passages"])


def score(questions, asked):
    passed = True
    for which, wording in enumerate(WORDINGS):
        rows = [(q, asked[which * len(questions) + n]) for n, q in enumerate(questions)]
        for q, row in rows:
            assert row["question"] == q["wordings"][which], q["id"]
        answerable = [(q, row) for q, row in rows if q["pages"]]
        without = [row for q, row in rows if not q["pages"]]
        print(f"\n{wording}: {len(answerable)} with an answer, {len(without)} without")
        for side in ("candidate", "control"):
            ids = {"gained": [], "lost": []}
            count = {"word": 0, side: 0}
            for q, row in answerable:
                before, after = right(row["word"], q["pages"]), right(row[side], q["pages"])
                count["word"] += before
                count[side] += after
                if before != after:
                    ids["gained" if after else "lost"].append(q["id"])
            gained, lost = len(ids["gained"]), len(ids["lost"])
            found = {s: sum(row[s]["status"] == "found" for row in without) for s in ("word", side)}
            empty = {s: sum(row[s]["status"] == "nothing_found" for row in without) for s in ("word", side)}
            fine = gained >= 10 and lost * 3 <= gained and found[side] <= found["word"] + 1
            print(f"  {side}: right {count['word']} -> {count[side]}, gained {gained}, lost {lost}; "
                  f"without an answer `found` {found['word']} -> {found[side]}, "
                  f"`nothing_found` {empty['word']} -> {empty[side]}")
            print(f"    gained {ids['gained']}\n    lost {ids['lost']}")
            if side == "candidate":
                print(f"    {'PASS' if fine else 'FAIL'}")
                passed &= fine
    print(f"\nCheck 5: {'PASS' if passed else 'FAIL'}")


def main():
    if sys.argv[1] == "--texts":
        questions = json.load(open(sys.argv[2], encoding="utf-8"))
        for which in range(len(WORDINGS)):
            for q in questions:
                text = q["wordings"][which]
                assert "\n" not in text, q["id"]
                print(text)
        return
    questions = json.load(open(sys.argv[1], encoding="utf-8"))
    asked = [json.loads(line) for line in open(sys.argv[2], encoding="utf-8")]
    assert len(asked) == len(WORDINGS) * len(questions), "those are answers to other questions"
    score(questions, asked)


if __name__ == "__main__":
    main()
