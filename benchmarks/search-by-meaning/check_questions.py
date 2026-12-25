"""Checks the questions of stage 2H's first gate before anything is scored.

    python3 check_questions.py <questions.json> <without-answer.txt> <passages.jsonl> <sha256>

`questions.json` is what `score.py` reads. `without-answer.txt` has the ids of the 40 questions that
the sources can't answer, one on each line, written down by whoever wrote the questions and not
made from `questions.json`. `passages.jsonl` is what the search's pages were cut into. `sha256` is
the hash of `questions.json` that was written down before.

It names questions by their id only. Exits 1 when anything is wrong: then nothing may be scored.
"""

import hashlib
import json
import sys
from collections import Counter
from pathlib import Path

ANSWERABLE, WITHOUT = 100, 40


def twice(values):
    return sorted(value for value, times in Counter(values).items() if times > 1)


def is_text(value):
    return isinstance(value, str) and value.strip() != ""


def shape(questions):
    """What is wrong with the form of each question. Nothing else can be checked until it is right."""
    if not isinstance(questions, list):
        return ["the file isn't a list"]
    wrong = []
    for at, q in enumerate(questions, 1):
        if not isinstance(q, dict) or not is_text(q.get("id")):
            wrong.append(f"question {at} has no id")
            continue
        wordings, pages = q.get("wordings"), q.get("pages")
        if not isinstance(wordings, list) or len(wordings) != 2 or not all(map(is_text, wordings)):
            wrong.append(f"{q['id']}: `wordings` isn't two texts")
        elif any(text.splitlines() != [text.strip()] for text in wordings):
            wrong.append(f"{q['id']}: a wording has a line break, or a space at an end")
        if not isinstance(pages, list) or not all(map(is_text, pages)):
            wrong.append(f"{q['id']}: `pages` isn't a list of page ids")
    return wrong


def content(questions, without, known):
    wrong = []
    answerable = [q for q in questions if q["pages"]]
    empty = {q["id"] for q in questions if not q["pages"]}
    if (len(answerable), len(empty)) != (ANSWERABLE, WITHOUT):
        wrong.append(f"{len(answerable)} with pages and {len(empty)} without, not {ANSWERABLE} and {WITHOUT}")
    if len(without) != WITHOUT or twice(without):
        wrong.append(f"the list of those without an answer hasn't {WITHOUT} different ids")
    for name in sorted(empty - set(without)):
        wrong.append(f"{name}: has no pages, and isn't on the list of those without an answer")
    for name in sorted(set(without) - empty):
        wrong.append(f"{name}: is on the list of those without an answer, and has pages or isn't there")
    for name in twice(q["id"] for q in questions):
        wrong.append(f"{name}: this id is there twice")
    asked = {}
    for q in questions:
        for text in q["wordings"]:
            plain = " ".join(text.casefold().split())
            if plain in asked:
                wrong.append(f"{q['id']}: a wording is also in {asked[plain]}")
            asked[plain] = q["id"]
    for q in answerable:
        for page in twice(q["pages"]):
            wrong.append(f"{q['id']}: {page} is on its list twice")
        for page in q["pages"]:
            if page not in known:
                wrong.append(f"{q['id']}: no passage is from {page}. It is mistyped, in a short form, "
                             "or a copy of another page: then list the original")
    return wrong


def main():
    if len(sys.argv) != 5:
        sys.exit(__doc__)
    read = Path(sys.argv[1]).read_bytes()
    without = Path(sys.argv[2]).read_text(encoding="utf-8").split()
    with open(sys.argv[3], encoding="utf-8") as lines:
        known = {json.loads(line)["page"] for line in lines} - {""}
    found = hashlib.sha256(read).hexdigest()
    print(f"sha256 of the questions: {found}")
    wrong = [] if found == sys.argv[4].lower() else [f"the hash written down is {sys.argv[4]}"]
    questions = json.loads(read)
    form = shape(questions)
    wrong += form or content(questions, without, known)
    if not form:
        with_pages = [q for q in questions if q["pages"]]
        print(f"{len(with_pages)} with an answer, {len(questions) - len(with_pages)} without, "
              f"{sum(len(q['pages']) for q in with_pages)} accepted pages, {len(known)} pages in the copy")
    for line in wrong:
        print(f"WRONG: {line}")
    print("The questions: " + ("FAIL. Score nothing." if wrong else "PASS"))
    sys.exit(bool(wrong))


if __name__ == "__main__":
    main()
