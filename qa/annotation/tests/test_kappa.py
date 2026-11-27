"""Synthetic tests for qa/annotation/kappa.py (stdlib unittest).

Run:  python3 -m unittest discover -s qa/annotation/tests -v
All data here is synthetic and exists only to check the arithmetic; it is
not annotation of any real utterance.
"""

import io
import os
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))

import kappa  # noqa: E402

HEADER = "utt_id\tposition\texpected\tlabel\trealized\n"


def rows(labels, utt="syn1", expected="T"):
    out = [HEADER]
    for i, lab in enumerate(labels):
        realized = "D" if lab == "S" else "-"
        out.append(f"{utt}\t{i}\t{expected}\t{lab}\t{realized}\n")
    return out


class CohenTextbook(unittest.TestCase):
    """2x2 table: 20 agree-correct, 5 A-correct/B-error, 10 A-error/B-correct,
    15 agree-error. p_o = 0.70, p_e = 0.5*0.6 + 0.5*0.4 = 0.50, kappa = 0.40."""

    def setUp(self):
        self.a = ["C"] * 25 + ["S"] * 25
        self.b = ["C"] * 20 + ["S"] * 5 + ["C"] * 10 + ["S"] * 15

    def test_kappa_value(self):
        A = kappa.parse_label_lines(rows(self.a))
        B = kappa.parse_label_lines(rows(self.b))
        items = kappa.align([A, B], "binary")
        k, p_o, p_e = kappa.cohen_kappa(items)
        self.assertAlmostEqual(p_o, 0.70)
        self.assertAlmostEqual(p_e, 0.50)
        self.assertAlmostEqual(k, 0.40)

    def test_cli(self):
        with tempfile.TemporaryDirectory() as d:
            pa, pb = os.path.join(d, "a.tsv"), os.path.join(d, "b.tsv")
            with open(pa, "w") as f:
                f.writelines(rows(self.a))
            with open(pb, "w") as f:
                f.writelines(rows(self.b))
            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = kappa.main([pa, pb, "--confusion"])
            self.assertEqual(rc, 0)
            self.assertIn("cohen_kappa=0.4000", buf.getvalue())


class CohenEdgeCases(unittest.TestCase):
    def test_perfect_agreement(self):
        labs = ["C", "S", "D", "X", "C"]
        A = kappa.parse_label_lines(rows(labs))
        k, p_o, _ = kappa.cohen_kappa(kappa.align([A, A], "type"))
        self.assertEqual(p_o, 1.0)
        self.assertAlmostEqual(k, 1.0)

    def test_undefined_when_single_category(self):
        A = kappa.parse_label_lines(rows(["C"] * 4))
        k, p_o, p_e = kappa.cohen_kappa(kappa.align([A, A], "binary"))
        self.assertIsNone(k)
        self.assertEqual(p_e, 1.0)

    def test_detail_mode_separates_realized_phone(self):
        a = kappa.parse_label_lines([HEADER, "u\t0\tTH\tS\tS\n", "u\t1\tIH\tC\t-\n"])
        b = kappa.parse_label_lines([HEADER, "u\t0\tTH\tS\tF\n", "u\t1\tIH\tC\t-\n"])
        self.assertEqual(kappa.cohen_kappa(kappa.align([a, b], "type"))[1], 1.0)
        self.assertEqual(kappa.cohen_kappa(kappa.align([a, b], "detail"))[1], 0.5)

    def test_insertion_slot_missing_counts_as_no_insertion(self):
        a = kappa.parse_label_lines([HEADER, "u\t0\tS\tC\t-\n", "u\ti1\t-\tI\tAH\n", "u\t1\tT\tC\t-\n"])
        b = kappa.parse_label_lines([HEADER, "u\t0\tS\tC\t-\n", "u\t1\tT\tC\t-\n"])
        items = kappa.align([a, b], "binary")
        self.assertEqual(len(items), 3)
        self.assertIn(("error", "correct"), items)


class Unjudgeable(unittest.TestCase):
    def test_u_excluded_for_all_annotators(self):
        a = kappa.parse_label_lines(rows(["C", "U", "S"]))
        b = kappa.parse_label_lines(rows(["C", "S", "S"]))
        dropped = []
        items = kappa.align([a, b], "binary", dropped)
        self.assertEqual(items, [("correct", "correct"), ("error", "error")])
        self.assertEqual(dropped, [("syn1", "1")])


class Validation(unittest.TestCase):
    def bad(self, line):
        with self.assertRaises(kappa.LabelFileError):
            kappa.parse_label_lines([HEADER, line])

    def test_rejects_unknown_phone(self):
        self.bad("u\t0\tAX\tC\t-\n")

    def test_rejects_unknown_label(self):
        self.bad("u\t0\tT\tQ\t-\n")

    def test_rejects_substitution_without_realized(self):
        self.bad("u\t0\tT\tS\t-\n")

    def test_rejects_substitution_to_same_phone(self):
        self.bad("u\t0\tT\tS\tT\n")

    def test_rejects_insertion_on_canonical_position(self):
        self.bad("u\t0\tT\tI\tAH\n")

    def test_rejects_mismatched_coverage(self):
        a = kappa.parse_label_lines(rows(["C", "C"]))
        b = kappa.parse_label_lines(rows(["C"]))
        with self.assertRaises(kappa.LabelFileError):
            kappa.align([a, b], "binary")


class Fleiss(unittest.TestCase):
    def test_wikipedia_example(self):
        # Worked example from the Wikipedia article "Fleiss' kappa":
        # 10 subjects, 14 raters, 5 categories; kappa = 0.210.
        counts = [
            [0, 0, 0, 0, 14],
            [0, 2, 6, 4, 2],
            [0, 0, 3, 5, 6],
            [0, 3, 9, 2, 0],
            [2, 2, 8, 1, 1],
            [7, 7, 0, 0, 0],
            [3, 2, 6, 3, 0],
            [2, 5, 3, 2, 2],
            [6, 5, 2, 1, 0],
            [0, 2, 2, 3, 7],
        ]
        self.assertAlmostEqual(kappa.fleiss_kappa(counts), 0.210, places=3)

    def test_two_raters_close_to_cohen(self):
        # With 2 raters and identical marginals Fleiss equals Cohen (Scott's pi).
        a = ["C", "C", "S", "S", "C", "S"]
        b = ["C", "S", "C", "S", "C", "S"]
        A = kappa.parse_label_lines(rows(a))
        B = kappa.parse_label_lines(rows(b))
        items = kappa.align([A, B], "binary")
        counts, _ = kappa.items_to_counts(items)
        ck, _, _ = kappa.cohen_kappa(items)
        self.assertAlmostEqual(kappa.fleiss_kappa(counts), ck)


if __name__ == "__main__":
    unittest.main()
