#!/usr/bin/env python3
"""Self-test for the size-budget check of tools/verify_apk.py (BL-02): runs it on made-up sizes.

Usage: python3 -I tools/tests/size_budget_test.py
"""

import importlib.util
import json
import sys
import unittest
from pathlib import Path

TOOLS = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("verify_apk", TOOLS / "verify_apk.py")
verify_apk = importlib.util.module_from_spec(spec)
spec.loader.exec_module(verify_apk)

BUDGET = {"apk_bytes": 7_500_000, "libaudioid_jni.so": 4_500_000}


def by_label(results):
    return {label: ok for label, ok, _ in results}


class SizeBudget(unittest.TestCase):
    def test_sizes_under_budget_pass(self):
        r = verify_apk.check_sizes(BUDGET, apk_bytes=6_869_795, jni_bytes=4_126_872)
        self.assertEqual(len(r), 2)
        self.assertTrue(all(ok for _, ok, _ in r), r)

    def test_sizes_exactly_at_budget_pass(self):
        r = verify_apk.check_sizes(BUDGET, apk_bytes=7_500_000, jni_bytes=4_500_000)
        self.assertTrue(all(ok for _, ok, _ in r), r)

    def test_a_bigger_library_fails_only_its_own_check(self):
        r = verify_apk.check_sizes(BUDGET, apk_bytes=6_869_795, jni_bytes=4_500_001)
        ok = by_label(r)
        self.assertEqual(sorted(ok.values()), [False, True], r)
        (label,) = [l for l, v in ok.items() if not v]
        self.assertIn("libaudioid_jni.so", label)

    def test_a_bigger_apk_fails_only_its_own_check(self):
        r = verify_apk.check_sizes(BUDGET, apk_bytes=7_500_001, jni_bytes=4_126_872)
        ok = by_label(r)
        self.assertEqual(sorted(ok.values()), [False, True], r)
        (label,) = [l for l, v in ok.items() if not v]
        self.assertIn("APK", label)

    def test_detail_shows_size_budget_and_headroom(self):
        (_, _, apk_detail), (_, _, so_detail) = verify_apk.check_sizes(
            BUDGET, apk_bytes=6_869_795, jni_bytes=4_126_872
        )
        self.assertIn("6869795", apk_detail)
        self.assertIn("7500000", apk_detail)
        self.assertIn("4126872", so_detail)
        self.assertIn("373128", so_detail)  # 4_500_000 - 4_126_872

    def test_missing_library_fails_instead_of_passing_silently(self):
        r = verify_apk.check_sizes(BUDGET, apk_bytes=6_869_795, jni_bytes=None)
        self.assertFalse(all(ok for _, ok, _ in r), r)

    def test_a_budget_without_a_limit_is_rejected(self):
        with self.assertRaises(KeyError):
            verify_apk.check_sizes({"apk_bytes": 1}, apk_bytes=1, jni_bytes=1)

    def test_the_committed_budget_file_is_valid(self):
        budget = verify_apk.load_size_budget(TOOLS / "size-budget.json")
        self.assertEqual(set(budget), {"apk_bytes", "libaudioid_jni.so"})
        for key, value in budget.items():
            self.assertIsInstance(value, int, key)
            self.assertGreater(value, 0, key)
        # the shipped 1.0.2 build (APK 6869795 B, library 4126872 B) must fit
        self.assertGreaterEqual(budget["apk_bytes"], 6_869_795)
        self.assertGreaterEqual(budget["libaudioid_jni.so"], 4_126_872)
        json.dumps(budget)


if __name__ == "__main__":
    sys.exit(unittest.main(verbosity=2))
