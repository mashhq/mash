"""CI's required check rejects the observed abandoned matrix and false skips."""

from __future__ import annotations

import json
import re
import subprocess
import sys
import unittest
from pathlib import Path

import ci_required


def context(rust: str = "true") -> dict[str, dict[str, object]]:
    # Real needs shapes: the merge-group run required all Rust jobs; its
    # queue-marked PR run skipped each conditional job, including matrices.
    result: dict[str, dict[str, object]] = {
        name: {"result": "success", "outputs": {}}
        for name in ci_required.ALWAYS | ci_required.CONDITIONAL
    }
    result["changes"]["outputs"] = {"rust": rust, "connector_canary": rust}
    if rust == "false":
        for name in ci_required.CONDITIONAL:
            result[name]["result"] = "skipped"
    return result


class RequiredTests(unittest.TestCase):
    def test_complete_rust_run_and_queue_pr_skips(self) -> None:
        ci_required.validate(context())
        ci_required.validate(context("false"))

    def test_observed_abandoned_connector_sdk_fails(self) -> None:
        # Merge-group CI 50150073760 supplied abandoned although its macOS
        # The connector SDK job was cancelled, with no runner or steps.
        payload = context()
        payload["connector-sdk"]["result"] = "abandoned"
        with self.assertRaisesRegex(ci_required.Refused, "connector-sdk"):
            ci_required.validate(payload)

    def test_canary_only_change_requires_the_focused_job(self) -> None:
        payload = context("false")
        payload["changes"]["outputs"] = {"rust": "false", "connector_canary": "true"}
        payload["connector-canary"]["result"] = "success"
        ci_required.validate(payload)
        payload["connector-canary"]["result"] = "skipped"
        with self.assertRaisesRegex(ci_required.Refused, "connector-canary"):
            ci_required.validate(payload)

    def test_no_dependency_accepts_failed_or_unknown_results(self) -> None:
        for name in ci_required.ALWAYS | ci_required.CONDITIONAL:
            for result in (
                "failure",
                "cancelled",
                "abandoned",
                "timed_out",
                "neutral",
                "pending",
                "",
                None,
                False,
                [],
                {},
            ):
                with self.subTest(name=name, result=result):
                    payload = context()
                    payload[name]["result"] = result
                    with self.assertRaises(ci_required.Refused):
                        ci_required.validate(payload)

    def test_missing_and_unexpected_dependencies_fail(self) -> None:
        for name in ci_required.ALWAYS | ci_required.CONDITIONAL:
            with self.subTest(name=name):
                payload = context()
                del payload[name]
                with self.assertRaises(ci_required.Refused):
                    ci_required.validate(payload)
        payload = context()
        payload["forgotten-new-job"] = {"result": "success"}
        with self.assertRaises(ci_required.Refused):
            ci_required.validate(payload)

    def test_skips_must_match_the_changes_decision(self) -> None:
        for rust in ("true", "false"):
            for name in ci_required.ALWAYS | ci_required.CONDITIONAL:
                with self.subTest(rust=rust, name=name):
                    payload = context(rust)
                    payload[name]["result"] = (
                        "success" if payload[name]["result"] == "skipped" else "skipped"
                    )
                    with self.assertRaisesRegex(ci_required.Refused, name):
                        ci_required.validate(payload)

    def test_missing_bad_output_and_malformed_contexts_fail(self) -> None:
        for outputs in (
            {},
            {"rust": None},
            {"rust": True},
            {"rust": ""},
            {"rust": "TRUE"},
            {"rust": []},
            {"rust": {}},
            [],
            None,
        ):
            with self.subTest(outputs=outputs):
                payload = context()
                payload["changes"]["outputs"] = outputs
                with self.assertRaises(ci_required.Refused):
                    ci_required.validate(payload)
        for payload in (None, [], {}, "success"):
            with self.assertRaises(ci_required.Refused):
                ci_required.validate(payload)
        for malformed in (None, [], "success", {}):
            invalid_payload: dict[str, object] = dict(context())
            invalid_payload["connector-sdk"] = malformed
            with self.assertRaises(ci_required.Refused):
                ci_required.validate(invalid_payload)

    def test_cli_receives_json_and_reports_failure(self) -> None:
        for payload, expected in (
            (json.dumps(context()), 0),
            (json.dumps(context("false")), 0),
            ("{", 1),
            ("", 1),
            ("null", 1),
            ("[]", 1),
        ):
            completed = subprocess.run(
                [sys.executable, str(Path(ci_required.__file__))],
                input=payload,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(completed.returncode, expected, completed.stderr)
        payload = context()
        payload["connector-sdk"]["result"] = "abandoned"
        completed = subprocess.run(
            [sys.executable, str(Path(ci_required.__file__))],
            input=json.dumps(payload),
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(completed.returncode, 1)
        self.assertIn("connector-sdk", completed.stderr)

    def test_workflow_uses_the_guard_for_its_exact_dependency_set(self) -> None:
        workflow = (
            Path(__file__).resolve().parents[1] / ".github/workflows/ci.yml"
        ).read_text()
        required = workflow.split("\n  required:\n", 1)[1].split("\n  deploy:\n", 1)[0]
        listed = re.search(r"needs: \[([^\]]+)\]", required)
        self.assertIsNotNone(listed)
        assert listed is not None
        self.assertEqual(
            set(listed[1].split(", ")), ci_required.ALWAYS | ci_required.CONDITIONAL
        )
        self.assertIn("${{ toJSON(needs) }}", required)
        self.assertIn("printf '%s' \"$NEEDS\" | python3 tools/ci_required.py", required)
        self.assertIn("uses: actions/checkout@", required)
        self.assertNotIn("join(needs.*.result", required)


if __name__ == "__main__":
    unittest.main()
