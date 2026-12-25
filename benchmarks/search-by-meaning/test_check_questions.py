"""python3 -B test_check_questions.py: slips in a made-up questions file, each caught."""

import copy
import unittest

from check_questions import content, shape

PAGES = [f"docs:content/page-{at}.md" for at in range(100)]
WITHOUT = [f"q{at}" for at in range(100, 140)]
GOOD = [
    {"id": f"q{at}", "wordings": [f"typed {at}", f"searched {at}"], "pages": PAGES[at : at + 1]}
    for at in range(140)
]


def wrong(slip=lambda questions: None, without=WITHOUT):
    questions = copy.deepcopy(GOOD)
    slip(questions)
    return shape(questions) or content(questions, without, set(PAGES))


class Slips(unittest.TestCase):
    def test_a_good_file(self):
        self.assertEqual(wrong(), [])

    def test_form(self):
        for name, slip in {
            "no pages": lambda q: q[3].pop("pages"),
            "pages are null": lambda q: q[3].update(pages=None),
            "pages are a text": lambda q: q[3].update(pages=PAGES[3]),
            "no id": lambda q: q[3].pop("id"),
            "one wording": lambda q: q[3].update(wordings=["typed"]),
            "an empty wording": lambda q: q[3].update(wordings=["typed", " "]),
            "a line break": lambda q: q[3].update(wordings=["typed\u2028twice", "searched"]),
        }.items():
            with self.subTest(name):
                self.assertTrue(wrong(slip))
        self.assertTrue(shape({"q1": []}))

    def test_content(self):
        for name, slip in {
            "a list left empty": lambda q: q[3].update(pages=[]),
            "a list left empty, another filled": lambda q: (q[3].update(pages=[]), q[120].update(pages=PAGES[:1])),
            "a mistyped page": lambda q: q[3].update(pages=["docs:content/pgae-3.md"]),
            "a page in the short form": lambda q: q[3].update(pages=["content/page-3.md"]),
            "one good page and one mistyped": lambda q: q[3]["pages"].append("docs:content/pgae.md"),
            "a page twice": lambda q: q[3].update(pages=PAGES[3:4] * 2),
            "an id twice": lambda q: q[4].update(id="q3"),
            "a wording twice": lambda q: q[4].update(wordings=["Typed  3", "searched other"]),
            "99 with an answer": lambda q: q.pop(0),
            "101 with an answer": lambda q: q.append({"id": "z", "wordings": ["a", "b"], "pages": PAGES[:1]}),
            "39 without": lambda q: q.pop(),
        }.items():
            with self.subTest(name):
                self.assertTrue(wrong(slip))

    def test_the_list_of_those_without_an_answer(self):
        self.assertTrue(wrong(without=WITHOUT[1:]))
        self.assertTrue(wrong(without=WITHOUT[1:] + WITHOUT[1:2]))
        self.assertTrue(wrong(without=WITHOUT[1:] + ["q3"]))


if __name__ == "__main__":
    unittest.main()
