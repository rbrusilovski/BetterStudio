"""Tests for the parts of fixture_describe that don't need Blender (roadmap 0.6).

Run: python -m unittest discover -s fixtures/blender -p "test_*.py" -v
"""

import math
import unittest

from fixture_describe import diff, dumps_stable, round6


class Round6Test(unittest.TestCase):
    def test_round6_turns_negative_zero_into_zero(self):
        self.assertEqual(round6(-1e-9), 0.0)
        self.assertEqual(math.copysign(1, round6(-1e-9)), 1.0)

    def test_round6_rounds_to_six_places(self):
        self.assertEqual(round6(0.12345678), 0.123457)


class DumpsStableTest(unittest.TestCase):
    def test_dumps_stable_sorts_rounds_and_ends_with_newline(self):
        self.assertEqual(
            dumps_stable({"b": -1e-7, "a": [1.23456789]}),
            '{\n  "a": [\n    1.234568\n  ],\n  "b": 0.0\n}\n',
        )


class DiffTest(unittest.TestCase):
    def test_diff_allows_small_float_noise(self):
        self.assertEqual(diff({"x": [1.0, 2.0]}, {"x": [1.000001, 2.0]}), [])

    def test_diff_reports_changed_values_with_their_path(self):
        self.assertEqual(
            diff({"n": "a", "x": [1.0]}, {"n": "b", "x": [1.1]}),
            ["$.n: expected 'a', got 'b'", "$.x[0]: expected 1.0, got 1.1"],
        )

    def test_diff_reports_missing_and_unexpected_keys(self):
        self.assertEqual(diff({"a": 1}, {"b": 1}), ["$.a: missing", "$.b: unexpected"])


if __name__ == "__main__":
    unittest.main()
