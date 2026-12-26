"""Verify that release and parser failures stay distinct and replay checks fail closed."""

import io
import json
import struct
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from connector_canary import discover, valid_version
from connector_canary_capture import reports_version
from connector_canary_catalog import CHANNELS
from connector_canary_model import Scenario, responses_events
from connector_canary_read import (
    FIRST,
    SECOND,
    VALUE,
    CanaryFailure,
    MessageWithTools,
    Reader,
    Snapshot,
    verify,
)
from connector_canary_report import load_reports


def row(identifier: str, role: str, content: str) -> MessageWithTools:
    return {"id": identifier, "role": role, "content": content, "dialogue_text": None}


def conversation() -> tuple[Snapshot, Snapshot]:
    call = row("tool-call", "assistant", "read the file")
    call["tools"] = {"tool_calls": [{"call_id": "read-1"}]}
    result = row("tool-result", "tool", VALUE)
    result["tools"] = {"tool_results": [{"call_id": "read-1"}]}
    first = Snapshot(
        "native-session",
        [row("first", "user", FIRST), call, result, row("answer", "assistant", VALUE)],
    )
    after = Snapshot(
        first.chat_id,
        [
            *first.rows,
            row("second", "user", SECOND),
            row("resumed", "assistant", VALUE),
        ],
    )
    return first, after


class CanariesTest(unittest.TestCase):
    def test_release_plan_covers_all_bundled_readers_and_survives_one_bad_feed(
        self,
    ) -> None:
        self.assertEqual(
            {channel.reader for channel in CHANNELS.values()},
            {"antigravity", "claude-code", "codex", "copilot", "cursor", "grok", "opencode"},
        )

        def open_feed(url: str, *, timeout: int) -> io.BytesIO:
            self.assertEqual(timeout, 15)
            if "copilot" in url:
                raise OSError("unavailable")
            if "visualstudio.com" in url:
                return io.BytesIO(b'["1.151.1","1.151.0"]')
            return io.BytesIO(b'{"version":"2.2.0"}')

        output = io.StringIO()
        with (
            patch("connector_canary.urlopen", side_effect=open_feed),
            patch("sys.stdout", output),
        ):
            self.assertEqual(discover(None, None), 0)
        plan = json.loads(output.getvalue())
        self.assertEqual(plan["unreachable"], ["copilot"])
        self.assertEqual(len(plan["include"]), len(CHANNELS) - 1)
        versions = {row["channel"]: row["version"] for row in plan["include"]}
        self.assertEqual(versions["copilot-vscode"], "1.151.1")
        captures = {entry["channel"]: entry["capture"] for entry in plan["include"]}
        self.assertEqual(captures["codex"], "fixture")
        self.assertEqual(captures["antigravity-cli"], "fixture")
        self.assertEqual(captures["copilot-vscode"], "fixture")
        self.assertEqual(captures["antigravity-ide"], "manual")
        self.assertEqual(captures["cursor-ide"], "manual")
        self.assertEqual(
            len({entry["cache"] for entry in plan["include"]}), len(CHANNELS) - 1
        )
        with self.assertRaises(ValueError):
            valid_version("1.2.3; something else")

    def test_resume_preserves_identity_and_pairs_the_tool_response(self) -> None:
        before, after = conversation()
        verify(before, after, records_tools=True)
        after.rows[2] = row("tool-result", "tool", VALUE)
        with self.assertRaisesRegex(CanaryFailure, "linked tool call and result"):
            verify(before, after, records_tools=True)
        verify(before, after, records_tools=False)
        after.rows[0] = row("rewritten-first", "user", FIRST)
        with self.assertRaisesRegex(CanaryFailure, "identity changed"):
            verify(before, after, records_tools=False)

    def test_resume_answer_must_follow_the_new_turn(self) -> None:
        before, after = conversation()
        after.rows.pop()
        with self.assertRaisesRegex(CanaryFailure, "resumed assistant answer"):
            verify(before, after, records_tools=True)

    def test_native_message_body_can_supply_dialogue(self) -> None:
        before, after = conversation()
        for message in after.rows:
            message["dialogue_text"] = ""
        verify(before, after, records_tools=True)

    def test_incomplete_scan_cannot_masquerade_as_empty_history(self) -> None:
        events = [
            {"type": "hello", "version": 1},
            {"type": "configured"},
            {"type": "scan_finished", "request_id": 1, "complete": False},
        ]
        output = io.BytesIO()
        for event in events:
            payload = json.dumps(event).encode()
            output.write(struct.pack("<I", len(payload)) + payload)
        output.seek(0)
        from unittest.mock import Mock

        reader = Reader(Mock(stdin=io.BytesIO(), stdout=output))
        with self.assertRaisesRegex(CanaryFailure, "incomplete discovery"):
            reader.scan([Path("synthetic-history")], 1)

    def test_pinned_cli_version_accepts_trailing_punctuation(self) -> None:
        self.assertTrue(reports_version("GitHub Copilot CLI 1.0.129.\n", "1.0.129"))
        self.assertTrue(reports_version("opencode v2.6.6\n", "2.6.6"))
        for different in ("1.0.1290", "1.0.129.1", "1.0.129-beta", "11.0.129"):
            with self.subTest(different=different):
                self.assertFalse(reports_version(different, "1.0.129"))

    def test_fixture_model_requires_a_real_tool_result_for_read_confirmation(
        self,
    ) -> None:
        scenario = Scenario("http://127.0.0.1")
        request = {
            "model": "canary",
            "input": [{"type": "message", "role": "user", "content": VALUE}],
            "tools": [{"name": "read", "parameters": {"properties": {"path": {}}}}],
        }
        events = list(responses_events(request, scenario))
        self.assertEqual(events[1]["item"]["arguments"], '{"path": "canary.txt"}')
        self.assertFalse(scenario.read_confirmed)
        request["input"].append({"type": "function_call_output", "output": VALUE})
        list(responses_events(request, scenario))
        self.assertTrue(scenario.read_confirmed)

    def test_reports_reject_unbounded_action_text(self) -> None:
        with TemporaryDirectory() as directory:
            base = Path(directory)
            result = base / "connector-canary-codex" / "result.json"
            result.parent.mkdir()
            data = {
                "schema": 1,
                "channel": "codex",
                "reader": "codex",
                "version": "0.179.0",
                "system": "Linux",
                "status": "capture_unavailable",
                "detail": "Capture requires OPENAI_API_KEY",
            }
            result.write_text(json.dumps(data), encoding="utf-8")
            self.assertEqual(load_reports(base)[0].status, "capture_unavailable")
            result = result.rename(base / "result.json")
            self.assertEqual(load_reports(base)[0].status, "capture_unavailable")
            result.write_text(
                json.dumps({**data, "detail": "https://untrusted.invalid/"}),
                encoding="utf-8",
            )
            with self.assertRaises(ValueError):
                load_reports(base)


if __name__ == "__main__":
    unittest.main()
