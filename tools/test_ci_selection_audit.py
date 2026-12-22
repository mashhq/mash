"""Verify that advisory comparisons preserve missing and failed evidence."""

import unittest

from ci_selection_audit import outcome, proposed_suites


class SelectionAuditTests(unittest.TestCase):
    def test_only_catalog_suites_with_evidence_are_admitted(self) -> None:
        self.assertEqual(
            proposed_suites({"suites": {"rust": "The ingestion entry point changed"}}),
            {"rust"},
        )
        for suites in ({"shell command": "run it"}, {"rust": ""}, {"rust": []}):
            with self.subTest(suites=suites), self.assertRaises(ValueError):
                proposed_suites({"suites": suites})

    def test_incomplete_or_cancelled_jobs_do_not_measure_a_miss(self) -> None:
        self.assertEqual(outcome(["pending", "success"]), "unobserved")
        self.assertEqual(outcome(["cancelled", "success"]), "unobserved")
        self.assertEqual(outcome([]), "unobserved")
        self.assertEqual(outcome(["cancelled", "failure"]), "failed")
        self.assertEqual(outcome(["skipped"]), "skipped")
        self.assertEqual(outcome(["skipped", "success"]), "passed")
