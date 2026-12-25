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
# How many fewer of the unanswerable questions may get `nothing_found` than with the word search.
MOST_LOST_EMPTY = 2


def right(side, pages):
    return any(page in pages for page, _ in side["passages"])


def score(questions, asked):
    met = {"candidate": True, "control": True}
    by_numbers = dict(met)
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
            numbers = gained >= 10 and lost * 3 <= gained and found[side] <= found["word"] + 1
            honest = empty[side] >= empty["word"] - MOST_LOST_EMPTY
            print(f"  {side}: right {count['word']} -> {count[side]}, gained {gained}, lost {lost}; "
                  f"without an answer `found` {found['word']} -> {found[side]}, "
                  f"`nothing_found` {empty['word']} -> {empty[side]}")
            print(f"    gained {ids['gained']}\n    lost {ids['lost']}")
            print(f"    check 5's numbers: {'met' if numbers else 'NOT met'}; "
                  f"limit on lost `nothing_found`: {'met' if honest else 'NOT met'}")
            met[side] &= numbers and honest
            by_numbers[side] &= numbers
    print(f"\nFirst gate, the candidate: {'PASS' if met['candidate'] else 'FAIL'}")
    print(f"The control, which decides nothing: check 5's numbers {'met' if by_numbers['control'] else 'NOT met'}, "
          f"with the limit on lost `nothing_found` {'met' if met['control'] else 'NOT met'}")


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
