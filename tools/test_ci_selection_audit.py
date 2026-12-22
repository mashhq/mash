"""Verify that advisory comparisons preserve missing and failed evidence."""

import unittest
from pathlib import Path
from unittest.mock import patch

from ci_selection_audit import ADVISER_ARTIFACT, artifact, outcome, proposed_suites


class SelectionAuditTests(unittest.TestCase):
    def test_reads_plan_from_the_hosted_artifact(self) -> None:
        def download(command: list[str], **_options: object) -> None:
            self.assertEqual(command[command.index("--name") + 1], "ci-test-plan.json")
            directory = Path(command[command.index("--dir") + 1])
            (directory / "ci-test-plan.json").write_text(
                '{"suites":{"rust":"The ingestion entry point changed"}}',
                encoding="utf-8",
            )

        with patch("ci_selection_audit.subprocess.run", side_effect=download):
            self.assertEqual(
                proposed_suites(artifact("mashhq/mash", 123, ADVISER_ARTIFACT)),
                {"rust"},
            )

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
