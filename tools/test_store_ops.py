"""Tests for the store-data-ops executors (tools/store_ops.py)."""

import json
import os
import stat
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))

import store_ops


class LockTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.previous = os.environ.get("MASH_STORE_LOCKS_DIR")
        os.environ["MASH_STORE_LOCKS_DIR"] = self.tmp.name

    def tearDown(self):
        if self.previous is None:
            os.environ.pop("MASH_STORE_LOCKS_DIR", None)
        else:
            os.environ["MASH_STORE_LOCKS_DIR"] = self.previous
        self.tmp.cleanup()

    def test_acquire_then_release(self):
        self.assertEqual(store_ops.acquire_lock("s1", "h1", "lane-a", 600), 0)
        self.assertEqual(store_ops.acquire_lock("s1", "h1", "lane-b", 600), 3)
        self.assertEqual(store_ops.release_lock("s1", "h1", "lane-b"), 4)
        self.assertEqual(store_ops.release_lock("s1", "h1", "lane-a"), 0)
        self.assertEqual(store_ops.acquire_lock("s1", "h1", "lane-b", 600), 0)

    def test_same_holder_refreshes(self):
        self.assertEqual(store_ops.acquire_lock("s1", "h1", "lane-a", 600), 0)
        self.assertEqual(store_ops.acquire_lock("s1", "h1", "lane-a", 600), 0)

    def test_stale_lock_is_reclaimed(self):
        self.assertEqual(store_ops.acquire_lock("s1", "h1", "lane-a", 600), 0)
        path = store_ops.lock_path(Path(self.tmp.name), "s1", "h1")
        record = json.loads(path.read_text())
        record["acquired_at"] = time.time() - 10_000
        path.write_text(json.dumps(record))
        self.assertEqual(store_ops.acquire_lock("s1", "h1", "lane-b", 600), 0)

    def test_distinct_stores_do_not_contend(self):
        self.assertEqual(store_ops.acquire_lock("s1", "h1", "lane-a", 600), 0)
        self.assertEqual(store_ops.acquire_lock("s2", "h1", "lane-b", 600), 0)
        self.assertEqual(store_ops.acquire_lock("s1", "h2", "lane-b", 600), 0)

    def test_release_without_lock_is_ok(self):
        self.assertEqual(store_ops.release_lock("nope", "h1", "lane-a"), 0)


class ScopeTests(unittest.TestCase):
    def test_valid_scopes(self):
        for scope in ("ops://stores/*", "ops://stores/claude-code", "ops://stores/cursor-*"):
            self.assertTrue(store_ops.parse_scope(scope))

    def test_invalid_scopes(self):
        for scope in ("stores/x", "ops://nodes/x", "ops://stores/", "ops://stores/a b", "ops://stores/a*b", "ops://stores/../x"):
            with self.assertRaises(ValueError, msg=scope):
                store_ops.parse_scope(scope)

    def test_covers(self):
        self.assertTrue(store_ops.scope_covers("ops://stores/*", "anything"))
        self.assertTrue(store_ops.scope_covers("ops://stores/claude-code", "claude-code"))
        self.assertFalse(store_ops.scope_covers("ops://stores/claude-code", "codex"))
        self.assertTrue(store_ops.scope_covers("ops://stores/cursor-*", "cursor-agent"))
        self.assertFalse(store_ops.scope_covers("ops://stores/cursor-*", "codex"))


class ProbeTests(unittest.TestCase):
    def fake_cli(self, payload: dict) -> str:
        script = Path(tempfile.mkdtemp()) / "fake-mash"
        script.write_text(f"#!/usr/bin/env python3\nimport json, sys\nprint(json.dumps({payload!r}))\n")
        script.chmod(script.stat().st_mode | stat.S_IEXEC)
        return str(script)

    def test_probe_passes_when_chat_present(self):
        cli = self.fake_cli({"results": [{"chat_id": "chat-1"}, {"chat_id": "chat-2"}]})
        self.assertEqual(store_ops.probe_known_content("some phrase", "chat-2", cli, None), 0)

    def test_probe_fails_when_chat_absent(self):
        cli = self.fake_cli({"results": [{"chat_id": "chat-9"}]})
        self.assertEqual(store_ops.probe_known_content("some phrase", "chat-2", cli, None), 1)

    def test_probe_missing_cli_is_usage_error(self):
        self.assertEqual(store_ops.probe_known_content("p", "c", "/nonexistent/mash", None), 2)


if __name__ == "__main__":
    unittest.main()
