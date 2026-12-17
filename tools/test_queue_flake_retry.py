"""Bounded retry authorization with real command adapters and durable claims."""

from __future__ import annotations

import copy
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import queue_flake_retry as retry

SOURCE = "a" * 40
QUEUE = "b" * 40
KNOWN = """FAIL [ 0.020s] (1/1) mash-server test_fixture
thread 'test_fixture' panicked at crates/mash-server/src/test_support.rs:91:2:
called `Result::unwrap()` on an `Err` value: AppError { kind: QdrantUnavailable, message: "Qdrant at http://fixture is running but did not answer in time" }
Summary [ 1.0s] 1 tests run: 0 passed, 1 failed
FAIL [ 0.020s] (1/1) mash-server test_fixture
"""
UNKNOWN = "FAIL [ 0.020s] (1/1) mash-server unknown_test\nassertion failed: incorrect result\n"


class RetryTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.head = self.root / "head"
        self.head.write_text(SOURCE)
        self.checks: dict[str, object] = {
            "total_count": 1,
            "check_runs": [
                {
                    "id": 30,
                    "head_sha": QUEUE,
                    "status": "completed",
                    "conclusion": "failure",
                    "details_url": "https://github.com/fixture/mash/actions/runs/10/job/20",
                }
            ],
        }
        self.job: dict[str, object] = {
            "check_run_url": "https://api.github.com/repos/fixture/mash/check-runs/30",
            "id": 20,
            "run_id": 10,
            "head_sha": QUEUE,
            "status": "completed",
            "conclusion": "failure",
            "steps": [
                {"name": "nextest", "status": "completed", "conclusion": "failure"}
            ],
        }
        self.run_payload = {
            "id": 10,
            "head_sha": QUEUE,
            "event": "merge_group",
            "status": "completed",
            "conclusion": "failure",
        }
        self.status = {"total_count": 0, "statuses": []}
        self.logs = KNOWN
        gh = self.root / "gh"
        gh.write_text("""#!/usr/bin/env python3
import json, os, pathlib, sys
root = pathlib.Path(os.environ['FIXTURE'])
args = sys.argv[1:]
with (root / 'calls').open('a') as output:
    output.write(json.dumps(args) + '\\n')
if args[:2] == ['pr', 'view']:
    print((root / 'head').read_text() if 'headRefOid' in args else '1')
elif args[:2] == ['api', 'graphql']:
    if any('enqueuePullRequest' in arg for arg in args):
        (root / 'enqueued').touch()
        print('QUEUED')
    else:
        counter = root / 'looks'
        look = int(counter.read_text()) + 1 if counter.exists() else 1
        counter.write_text(str(look))
        changed = (root / 'source-changed-while-queued').exists()
        queued = look == 1 or (changed and look == 2)
        source = 'c'*40 if changed and look == 2 else 'a'*40
        values = ['OPEN', '-', 'AWAITING_CHECKS' if queued else '-', '1' if queued else '-', 'b'*40 if queued else '-', '-', '-', '2030-01-01T00:00:00Z', '-' if queued else '2030-01-01T00:01:00Z', '-' if queued else 'b'*40, '-' if queued else 'FAILED_CHECKS', source]
        print('\\t'.join(values))
elif args[0] == 'api':
    endpoint = args[1]
    name = 'checks' if 'check-runs' in endpoint else 'status' if '/status?' in endpoint else 'job' if '/jobs/' in endpoint else 'run'
    print((root / (name + '.json')).read_text())
elif args[:2] == ['run', 'view']:
    print((root / 'log').read_text())
else:
    sys.exit(2)
""")
        gh.chmod(0o700)
        bd = self.root / "bd"
        bd.write_text("""#!/usr/bin/env python3
import os, pathlib, sys, time
root = pathlib.Path(os.environ['FIXTURE'])
with (root / 'beads').open('a') as output:
    output.write(sys.argv[-1] + '\\n')
if os.environ.get('BD_MODE') == 'timeout':
    time.sleep(2)
sys.exit(1 if os.environ.get('BD_MODE') == 'failure' else 0)
""")
        bd.chmod(0o700)
        self.env = dict(
            os.environ,
            FIXTURE=str(self.root),
            MASH_GH=str(gh),
            MASH_BD=str(bd),
            MASH_QUEUE_LOGS=str(self.root / "receipts"),
        )
        self.write_fixtures()

    def write_fixtures(self) -> None:
        for name, value in (
            ("checks", self.checks),
            ("job", self.job),
            ("run", self.run_payload),
            ("status", self.status),
        ):
            (self.root / f"{name}.json").write_text(json.dumps(value))
        (self.root / "log").write_text(self.logs)

    def authorize(self) -> subprocess.CompletedProcess[str]:
        self.write_fixtures()
        return subprocess.run(
            [
                sys.executable,
                "-B",
                str(Path(retry.__file__)),
                "fixture/mash",
                "1",
                QUEUE,
                SOURCE,
            ],
            env=self.env,
            check=False,
            text=True,
            capture_output=True,
            timeout=10,
        )

    def test_recorded_retry_once_across_invocations(self) -> None:
        self.assertEqual(self.authorize().returncode, 0)
        self.assertNotEqual(self.authorize().returncode, 0)
        note = (self.root / "beads").read_text()
        self.assertEqual(note.count("mash-queue-retry:v1"), 1)
        self.assertNotIn("AppError", note)
        receipt = self.root / "receipts" / f"fixture__mash-1-{SOURCE}"
        self.assertTrue((receipt / "recorded").exists())
        self.assertEqual(
            json.loads((receipt / "decision.json").read_text())["queue_commit"], QUEUE
        )

    def test_unknown_and_mixed_failures_refused(self) -> None:
        for log in (UNKNOWN, KNOWN + UNKNOWN):
            with self.subTest(log=log):
                self.logs = log
                self.assertNotEqual(self.authorize().returncode, 0)
        self.assertFalse((self.root / "beads").exists())

    def test_missing_views_known_signature(self) -> None:
        self.logs = KNOWN.replace(
            'kind: QdrantUnavailable, message: "Qdrant at http://fixture is running but did not answer in time"',
            'kind: SearchNotReady, message: "Qdrant views are missing; refresh required"',
        )
        self.assertEqual(self.authorize().returncode, 0)
        self.assertIn("qdrant-fixture-startup-views", (self.root / "beads").read_text())

    def test_multiple_failed_steps_cannot_hide_unknown_later_step(self) -> None:
        self.job["steps"] = [
            {"status": "completed", "conclusion": "failure"},
            {"status": "completed", "conclusion": "failure"},
        ]
        self.assertNotEqual(self.authorize().returncode, 0)
        self.assertFalse((self.root / "beads").exists())

    def test_known_failure_does_not_hide_unclassified_other_check(self) -> None:
        checks = self.checks["check_runs"]
        assert isinstance(checks, list)
        self.checks = {
            "total_count": 2,
            "check_runs": checks
            + [{"head_sha": QUEUE, "status": "completed", "conclusion": "timed_out"}],
        }
        self.assertNotEqual(self.authorize().returncode, 0)
        self.assertFalse((self.root / "beads").exists())

    def test_cross_repository_job_refused(self) -> None:
        self.checks["check_runs"] = [
            {
                "id": 30,
                "head_sha": QUEUE,
                "status": "completed",
                "conclusion": "failure",
                "details_url": "https://github.com/other/mash/actions/runs/10/job/20",
            }
        ]
        self.assertNotEqual(self.authorize().returncode, 0)

    def test_missing_and_incomplete_evidence_refused(self) -> None:
        payloads: list[dict[str, object]] = [
            {},
            {"total_count": 2, "check_runs": []},
            {"total_count": 0, "check_runs": []},
        ]
        for payload in payloads:
            self.checks = payload
            self.assertNotEqual(self.authorize().returncode, 0)

    def test_wrong_job_run_or_commit_refused(self) -> None:
        original = copy.deepcopy(self.job)
        for key, value in (
            ("id", 21),
            ("run_id", 11),
            ("head_sha", SOURCE),
            ("status", "in_progress"),
            ("steps", []),
            (
                "check_run_url",
                "https://api.github.com/repos/fixture/mash/check-runs/31",
            ),
        ):
            self.job = original | {key: value}
            self.assertNotEqual(self.authorize().returncode, 0)

    def test_legacy_unknown_status_refused(self) -> None:
        self.status = {"total_count": 1, "statuses": [{"state": "failure"}]}
        self.assertNotEqual(self.authorize().returncode, 0)

    def test_source_change_refused(self) -> None:
        self.head.write_text("c" * 40)
        self.assertNotEqual(self.authorize().returncode, 0)
        self.assertFalse((self.root / "beads").exists())

    def test_beads_failure_consumes_claim(self) -> None:
        self.env["BD_MODE"] = "failure"
        self.assertNotEqual(self.authorize().returncode, 0)
        self.env["BD_MODE"] = "success"
        self.assertNotEqual(self.authorize().returncode, 0)
        self.assertEqual(
            (self.root / "beads").read_text().count("mash-queue-retry:v1"), 1
        )

    def test_beads_timeout_consumes_claim(self) -> None:
        self.write_fixtures()
        with (
            patch.dict(os.environ, self.env | {"BD_MODE": "timeout"}),
            patch.object(retry, "COMMAND_TIMEOUT", 0.4),
            self.assertRaises(retry.Refused),
        ):
            retry.authorize("fixture/mash", "1", QUEUE, SOURCE)
        self.assertNotEqual(self.authorize().returncode, 0)
        self.assertEqual(
            (self.root / "beads").read_text().count("mash-queue-retry:v1"), 1
        )

    def test_command_output_is_bounded(self) -> None:
        with self.assertRaises(retry.Refused):
            retry.command(
                [sys.executable, "-c", "print('x' * 10000)"], self.root, limit=100
            )

    def test_shell_requeues_only_once_after_successful_recording(self) -> None:
        self.write_fixtures()
        environment = self.env | {
            "MASH_ARTIFACT_REPO": "fixture/mash",
            "MASH_QUEUE_POLL": "0",
            "MASH_QUEUE_WAIT": "5",
        }
        result = subprocess.run(
            [
                "bash",
                str(Path(retry.__file__).with_name("merge-queue.sh")),
                "wait",
                "1",
            ],
            env=environment,
            check=False,
            text=True,
            capture_output=True,
            timeout=10,
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertTrue((self.root / "enqueued").exists(), result.stderr)
        calls = (self.root / "calls").read_text()
        self.assertEqual(calls.count("enqueuePullRequest(input:"), 1)
        self.assertIn("expectedHeadOid: $head", calls)
        self.assertEqual(
            (self.root / "beads").read_text().count("mash-queue-retry:v1"), 1
        )

    def test_queue_commit_is_never_rebound_to_changed_source(self) -> None:
        (self.root / "source-changed-while-queued").touch()
        result = subprocess.run(
            [
                "bash",
                str(Path(retry.__file__).with_name("merge-queue.sh")),
                "wait",
                "1",
            ],
            env=self.env
            | {
                "MASH_ARTIFACT_REPO": "fixture/mash",
                "MASH_QUEUE_POLL": "0",
                "MASH_QUEUE_WAIT": "5",
            },
            capture_output=True,
            check=False,
            timeout=10,
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse((self.root / "enqueued").exists())
        self.assertFalse((self.root / "beads").exists())


if __name__ == "__main__":
    unittest.main()
