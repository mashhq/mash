"""The hooks under Copilot CLI's own events, under Mash's OpenCode plugin and
under Antigravity's and Cursor's events: each host's payload shape, the output
it honours, and saving only when the binary can cite its sessions."""

from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from typing import Any

HOOKS = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(HOOKS))

import recall_common as common  # noqa: E402

ORIGIN = "https://example.test/repo.git"
# A stand-in Mash: version info from $FAKE_SESSIONS, one search result, and
# an MCP server that only recalls no records.
FAKE = """
import json, os, sys
if sys.argv[1] == "mcp":  # Recall answers that nothing is saved.
    for line in sys.stdin:
        request = json.loads(line)
        if request["method"] == "initialize":
            result = {"protocolVersion": request["params"]["protocolVersion"]}
        elif request["method"] != "tools/call":
            continue
        elif request["params"]["name"] == "recall_records":
            result = {"structuredContent": {"records": [], "truncated": False}}
        else:
            sys.exit(1)
        print(json.dumps({"jsonrpc": "2.0", "id": request["id"], "result": result}))
        sys.stdout.flush()
    sys.exit(0)
if sys.argv[1] == "--version-info":
    info = {"record_citations": ["message_id", "session_id"]}
    if os.environ.get("FAKE_SESSIONS"):
        info["session_citations"] = os.environ["FAKE_SESSIONS"].split(",")
    print(json.dumps(info))
elif sys.argv[1] == "search":
    match = {"message_id": "m1", "created_at": 1_793_178_060_000, "snippet": "moved it"}
    chat = {"chat_id": "earlier", "title": "Earlier work", "matches": [match]}
    print(json.dumps({"results": [chat], "next_offset": None}))
else:
    print(json.dumps({"chats": [], "next_offset": None}))
"""


class Shapes(unittest.TestCase):
    def test_copilot_payload_is_read_like_the_others(self) -> None:
        native = {
            "sessionId": "s1",
            "cwd": "/work",
            "toolName": "view",
            "toolArgs": {"path": "/work/a.py", "view_range": [1, 9]},
        }
        payload = common.from_host(native)
        self.assertEqual(payload["session_id"], "s1")
        self.assertEqual(payload["tool_name"], "Read")
        self.assertEqual(payload["tool_input"]["file_path"], "/work/a.py")
        self.assertEqual(payload[common.HOST], common.COPILOT)
        # Another Copilot tool is not mistaken for a file read.
        edited = common.from_host({**native, "toolName": "edit"})
        self.assertEqual(edited["tool_name"], "edit")
        # A prompt event has no tool at all.
        prompt = common.from_host({"sessionId": "s1", "cwd": "/work", "prompt": "hi"})
        self.assertIsNone(prompt["tool_input"]["file_path"])

    def test_other_payloads_pass_through(self) -> None:
        claude = {"session_id": "s1", "tool_name": "Read", "cwd": "/work"}
        self.assertIs(common.from_host(claude), claude)
        self.assertEqual(
            common.from_host(["not", "a", "payload"]), ["not", "a", "payload"]
        )

    def test_each_host_gets_the_output_it_honours(self) -> None:
        copilot = common.from_host({"sessionId": "s1", "cwd": "/work"})
        self.assertEqual(
            json.loads(common.reply("SessionStart", "text", copilot)),
            {"additionalContext": "text"},
        )
        wrapped = json.loads(common.reply("SessionStart", "text", {"session_id": "s1"}))
        self.assertEqual(
            wrapped["hookSpecificOutput"],
            {"hookEventName": "SessionStart", "additionalContext": "text"},
        )
        antigravity = common.from_host({"conversationId": "c1"})
        self.assertEqual(
            json.loads(common.reply("SessionStart", "text", antigravity)),
            {"injectSteps": [{"systemMessage": {"systemMessage": "text"}}]},
        )
        cursor = common.from_host({"cursor_version": "3.32.4"})
        self.assertEqual(
            json.loads(common.reply("SessionStart", "text", cursor)),
            {"additional_context": "text"},
        )
        # With nothing to add, only Antigravity and Cursor are still owed JSON.
        self.assertEqual(common.silence(antigravity), "{}")
        self.assertEqual(common.silence(cursor), "{}")
        self.assertEqual(common.silence(copilot), "")
        self.assertEqual(common.silence(None), "")

    def test_antigravity_payload_is_read_like_the_others(self) -> None:
        # The fields Google documents for hook input.
        native = {
            "conversationId": "c1",
            "workspacePaths": ["/work", "/other"],
            "transcriptPath": "/tmp/transcript.jsonl",
            "lastUserInput": "what did we decide yesterday?",
            "invocationNum": 0,
        }
        payload = common.from_host(native)
        self.assertEqual(payload["session_id"], "c1")
        self.assertEqual(payload["cwd"], "/work")
        self.assertEqual(payload["prompt"], native["lastUserInput"])
        self.assertEqual(payload[common.HOST], common.ANTIGRAVITY)
        # PreInvocation fires before every model call: only a turn's first
        # carries the prompt, and a missing or odd count is not the first.
        for count in (1, 7, None, "0", False):
            later = common.from_host({**native, "invocationNum": count})
            self.assertNotIn("prompt", later, count)
        missing = {key: native[key] for key in ("conversationId", "lastUserInput")}
        self.assertNotIn("prompt", common.from_host(missing))
        # A file read: the CLI's tool and argument, and the IDE's documented
        # ones. Any other tool is left as it is, and so is a nameless read.
        for tool, argument in (("read_file", "Path"), ("view_file", "AbsolutePath")):
            call = {"name": tool, "id": "t1", "args": {argument: "/work/a.rs"}}
            read = common.from_host({**native, "toolCall": call})
            self.assertEqual(read["tool_name"], "Read")
            self.assertEqual(read["tool_input"], {"file_path": "/work/a.rs"})
        other = {"name": "run_command", "args": {"Path": "/work/a.rs"}}
        self.assertNotIn("tool_name", common.from_host({**native, "toolCall": other}))
        nameless = common.from_host({**native, "toolCall": {"name": "read_file"}})
        self.assertEqual(nameless["tool_input"], {"file_path": None})
        # A workspace named as a file URL, and none at all.
        url = common.from_host({**native, "workspacePaths": ["file:///work"]})
        self.assertEqual(url["cwd"], "/work")
        for paths in ([], None, [7], "/work"):
            bare = common.from_host({**native, "workspacePaths": paths})
            self.assertNotIn("cwd", bare, paths)
        odd = common.from_host({"conversationId": 7, "lastUserInput": ["x"]})
        self.assertNotIn("session_id", odd)
        self.assertEqual(odd[common.HOST], common.ANTIGRAVITY)

    def test_cursor_payload_is_read_like_the_others(self) -> None:
        # The fields Cursor documents for every hook, then for postToolUse.
        native = {
            "conversation_id": "conv-1",
            "generation_id": "gen-1",
            "model": "some-model",
            "hook_event_name": "postToolUse",
            "cursor_version": "3.32.4",
            "workspace_roots": ["/work", "/other"],
            "user_email": None,
            "transcript_path": None,
            "tool_name": "Read",
            "tool_input": {"path": "/work/a.py", "limit": 40},
            "tool_output": "{}",
            "tool_use_id": "t1",
            "cwd": "/home/someone/.cursor/plugins/local/mash",
            "duration": 12,
        }
        payload = common.from_host(native)
        self.assertEqual(payload[common.HOST], common.CURSOR)
        self.assertEqual(payload["session_id"], "conv-1")
        # The project is the workspace, not where the hook happens to run.
        self.assertEqual(payload["cwd"], "/work")
        self.assertEqual(payload["tool_name"], "Read")
        self.assertEqual(payload["tool_input"]["file_path"], "/work/a.py")
        self.assertEqual(payload["tool_input"]["limit"], 40)
        # The file is found under whichever likely name the tool uses.
        for field in common.CURSOR_FILE_FIELDS:
            named = common.from_host({**native, "tool_input": {field: "/work/b.py"}})
            self.assertEqual(named["tool_input"]["file_path"], "/work/b.py", field)
        unnamed = common.from_host({**native, "tool_input": {"command": "ls"}})
        self.assertNotIn("file_path", unnamed["tool_input"])
        # sessionStart also names the session; the conversation is still used,
        # so a later file read belongs to the same session.
        start = {
            "conversation_id": "conv-1",
            "session_id": "another-name",
            "hook_event_name": "sessionStart",
            "cursor_version": "3.32.4",
            "workspace_roots": ["/work"],
            "is_background_agent": False,
            "composer_mode": "agent",
        }
        started = common.from_host(start)
        self.assertEqual(started["session_id"], "conv-1")
        self.assertEqual(started["cwd"], "/work")
        # Missing or oddly typed fields are left out, never guessed.
        bare = common.from_host({"cursor_version": "3.32.4"})
        self.assertNotIn("session_id", bare)
        self.assertNotIn("cwd", bare)
        for roots in ([], None, [7], "/work"):
            odd = common.from_host({**start, "workspace_roots": roots})
            self.assertNotIn("cwd", odd, roots)
        kept = common.from_host({**start, "conversation_id": 7})
        self.assertEqual(kept["session_id"], "another-name")


class Hosted(unittest.TestCase):
    """A project and a stand-in Mash for running the hook scripts."""

    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.repo = self.root / "repo"
        (self.repo / "app").mkdir(parents=True)
        subprocess.run(["git", "init", "-q", str(self.repo)], check=True)
        remote = ["git", "-C", str(self.repo), "remote", "add", "origin", ORIGIN]
        subprocess.run(remote, check=True)
        self.large = self.repo / "app" / "schema.sql"
        self.large.write_text("-- schema\n" * 400)
        (self.root / "fake.py").write_text(FAKE)
        binary = self.root / "mash"
        binary.write_text(
            f'#!/bin/sh\nexec {sys.executable} {self.root}/fake.py "$@"\n'
        )
        binary.chmod(0o755)
        self.env = {**os.environ, "MASH_BIN": str(binary), "MASH_AUTO_INDEX": "off"}
        self.env["MASH_RECALL_STATE_DIR"] = str(self.root / "state")
        self.env.pop("FAKE_SESSIONS", None)

    def run_raw(self, script: str, stdin: bytes) -> bytes:
        command = [sys.executable, str(HOOKS / script)]
        result = subprocess.run(command, input=stdin, capture_output=True, env=self.env)
        self.assertEqual(result.returncode, 0)
        return result.stdout

    def run_hook(self, script: str, payload: dict[str, Any]) -> dict[str, Any]:
        output = self.run_raw(script, json.dumps(payload).encode())
        return json.loads(output) if output else {}


class UnderCopilot(Hosted):
    def test_file_read_recall_arrives_as_top_level_context(self) -> None:
        payload = {
            "sessionId": "current",
            "cwd": str(self.repo),
            "toolName": "view",
            "toolArgs": {"path": str(self.large)},
            "toolResult": {"resultType": "success", "textResultForLlm": "-- schema"},
        }
        output = self.run_hook("file_context.py", payload)
        self.assertEqual(list(output), ["additionalContext"])
        self.assertIn("app/schema.sql", output["additionalContext"])
        self.assertIn("moved it", output["additionalContext"])
        # Once per file and session, as for the other hosts.
        self.assertEqual(self.run_hook("file_context.py", payload), {})
        # Viewing a directory, or another tool, shows nothing.
        other = {
            **payload,
            "sessionId": "another",
            "toolArgs": {"path": str(self.repo)},
        }
        self.assertEqual(self.run_hook("file_context.py", other), {})

    def test_saving_waits_for_a_binary_that_can_cite_copilot(self) -> None:
        payload = {
            "sessionId": "current",
            "cwd": str(self.repo),
            "prompt": "from now on, always use tabs in this repo",
        }
        # A binary that predates Copilot citations: no instruction it cannot honour.
        self.assertEqual(self.run_hook("prompt_recall.py", payload), {})
        self.env["FAKE_SESSIONS"] = "claude-code,codex"
        self.assertEqual(self.run_hook("prompt_recall.py", payload), {})
        self.env["FAKE_SESSIONS"] = "claude-code,codex,copilot"
        output = self.run_hook("prompt_recall.py", payload)
        self.assertEqual(list(output), ["additionalContext"])
        self.assertIn('"session_id":"current"', output["additionalContext"])
        # The same binary still serves the hosts it always could, by their shape.
        self.env["FAKE_SESSIONS"] = ""
        claude = {
            "session_id": "current",
            "cwd": str(self.repo),
            "prompt": payload["prompt"],
        }
        wrapped = self.run_hook("prompt_recall.py", claude)
        self.assertIn("hookSpecificOutput", wrapped)

    def test_session_start_speaks_copilots_shape(self) -> None:
        self.env["FAKE_SESSIONS"] = "copilot"
        payload = {"sessionId": "current", "cwd": str(self.repo), "source": "new"}
        output = self.run_hook("session_start.py", payload)
        self.assertEqual(list(output), ["additionalContext"])
        self.assertIn("Mash memory:", output["additionalContext"])


class UnderOpencode(Hosted):
    """Mash's OpenCode plugin sends the shape the hooks already read, marked
    with its host, and reads the reply Claude Code's hooks get."""

    def payload(self, **fields: Any) -> dict[str, Any]:
        return {
            "session_id": "ses_current",
            "cwd": str(self.repo),
            common.HOST: common.OPENCODE,
            **fields,
        }

    def test_payload_is_left_as_sent(self) -> None:
        payload = self.payload(tool_name="Read")
        self.assertIs(common.from_host(payload), payload)

    def test_file_read_recall_arrives_wrapped(self) -> None:
        payload = self.payload(
            tool_name="Read", tool_input={"file_path": str(self.large)}
        )
        output = self.run_hook("file_context.py", payload)
        context = output["hookSpecificOutput"]["additionalContext"]
        self.assertIn("app/schema.sql", context)

    def test_saving_waits_for_a_binary_that_cites_opencode_sessions(self) -> None:
        prompt = self.payload(prompt="From now on, always run the linter first.")
        start = self.payload(source="startup")
        # This binary reads other hosts' sessions, not OpenCode's: an agent
        # told to cite its session would have the citation refused.
        self.env["FAKE_SESSIONS"] = "claude-code,codex,copilot"
        self.assertEqual(self.run_hook("prompt_recall.py", prompt), {})
        self.assertEqual(self.run_hook("session_start.py", start), {})
        # One that lists OpenCode gets the same instructions as the others.
        self.env["FAKE_SESSIONS"] = "claude-code,codex,copilot,opencode"
        output = self.run_hook("prompt_recall.py", prompt)
        context = output["hookSpecificOutput"]["additionalContext"]
        self.assertIn('"session_id":"ses_current"', context)
        output = self.run_hook("session_start.py", start)
        self.assertIn("Mash memory:", output["hookSpecificOutput"]["additionalContext"])


class UnderAntigravity(Hosted):
    """Antigravity's own events, in the shapes the CLI (agy 1.5.19) sent in
    sessions run against a scripted model and against Gemini."""

    def payload(self, **fields: Any) -> dict[str, Any]:
        return {
            "conversationId": "conv-current",
            "cwd": str(self.repo),
            "workspacePaths": [str(self.repo)],
            "transcriptPath": str(self.root / "transcript.jsonl"),
            **fields,
        }

    def test_file_read_recall_arrives_with_the_next_model_call(self) -> None:
        call = {"name": "read_file", "id": "t1", "args": {"Path": str(self.large)}}
        payload = self.payload(hookEventName="PostToolUse", toolCall=call, error="")
        # Antigravity takes only the empty object from PostToolUse.
        self.assertEqual(
            self.run_raw("file_context.py", json.dumps(payload).encode()), b"{}"
        )
        # Another conversation's next call is not given this one's note.
        elsewhere = self.payload(conversationId="conv-other", invocationNum=1)
        self.assertEqual(
            self.run_raw("prompt_recall.py", json.dumps(elsewhere).encode()), b"{}"
        )
        # The model call after the read carries it, once.
        after = self.payload(lastUserInput="read the schema", invocationNum=1)
        text = self.message(self.run_hook("prompt_recall.py", after))
        self.assertIn("app/schema.sql", text)
        self.assertIn("moved it", text)
        self.assertEqual(
            self.run_raw("prompt_recall.py", json.dumps(after).encode()), b"{}"
        )
        # Once per file and session: a second read leaves nothing.
        self.run_raw("file_context.py", json.dumps(payload).encode())
        self.assertEqual(
            self.run_raw("prompt_recall.py", json.dumps(after).encode()), b"{}"
        )
        # Another tool, in another conversation, leaves nothing either.
        other = self.payload(
            conversationId="conv-other",
            toolCall={"name": "run_command", "args": {"Path": str(self.large)}},
        )
        self.assertEqual(
            self.run_raw("file_context.py", json.dumps(other).encode()), b"{}"
        )
        self.assertEqual(
            self.run_raw("prompt_recall.py", json.dumps(elsewhere).encode()), b"{}"
        )

    def message(self, output: dict[str, Any]) -> str:
        self.assertEqual(list(output), ["injectSteps"])
        (step,) = output["injectSteps"]
        self.assertEqual(list(step), ["systemMessage"])
        return step["systemMessage"]["systemMessage"]

    def test_a_turns_first_model_call_gets_the_history_nudge(self) -> None:
        prompt = "what did we decide about the schema last week?"
        first = self.payload(lastUserInput=prompt, invocationNum=0)
        self.assertIn(
            "search Mash history",
            self.message(self.run_hook("prompt_recall.py", first)),
        )
        # Later calls of the same turn, and a prompt needing no nudge, get
        # the empty object: Antigravity expects JSON either way.
        later = self.payload(lastUserInput=prompt, invocationNum=3)
        self.assertEqual(
            self.run_raw("prompt_recall.py", json.dumps(later).encode()), b"{}"
        )
        plain = self.payload(lastUserInput="add a test", invocationNum=0)
        self.assertEqual(
            self.run_raw("prompt_recall.py", json.dumps(plain).encode()), b"{}"
        )

    def test_saving_is_never_offered_for_a_session_mash_cannot_check(self) -> None:
        # Even a binary that cites every other host does not read
        # Antigravity's sessions, so no hook asks for a citation of one.
        self.env["FAKE_SESSIONS"] = "claude-code,codex,copilot,opencode"
        lasting = self.payload(
            lastUserInput="From now on, always run the linter first.", invocationNum=0
        )
        self.assertEqual(self.run_hook("prompt_recall.py", lasting), {})
        self.assertEqual(self.run_hook("session_start.py", self.payload()), {})
        # A binary that lists Antigravity would be asked, as for the others.
        self.env["FAKE_SESSIONS"] = "antigravity"
        text = self.message(self.run_hook("prompt_recall.py", lasting))
        self.assertIn('"session_id":"conv-current"', text)
        self.assertIn(
            "Mash memory:",
            self.message(self.run_hook("session_start.py", self.payload())),
        )

    def test_hooks_fail_open_on_payloads_the_documentation_does_not_promise(
        self,
    ) -> None:
        for script in ("session_start.py", "prompt_recall.py"):
            # No workspace, no conversation, wrong types: still exit 0 with
            # JSON, because the payload is recognisably Antigravity's.
            for payload in (
                {"conversationId": "c"},
                {"conversationId": None, "workspacePaths": "nowhere"},
                self.payload(workspacePaths=[str(self.root / "missing")]),
                self.payload(lastUserInput={"text": "remember when"}, invocationNum=0),
            ):
                output = self.run_raw(script, json.dumps(payload).encode())
                self.assertEqual(output, b"{}", (script, payload))
            # Input that is not a payload at all gets no output.
            for stdin in (b"", b"not json", b"[1, 2]", b"null"):
                self.assertEqual(self.run_raw(script, stdin), b"", (script, stdin))


class UnderCursor(Hosted):
    """Cursor's own events, built from the shapes Cursor documents; no live
    session has run these hooks."""

    def payload(self, **fields: Any) -> dict[str, Any]:
        return {
            "conversation_id": "conv-current",
            "hook_event_name": "sessionStart",
            "cursor_version": "3.32.4",
            "workspace_roots": [str(self.repo)],
            **fields,
        }

    def read(self, **fields: Any) -> dict[str, Any]:
        defaults = {
            "hook_event_name": "postToolUse",
            "tool_name": "Read",
            "tool_input": {"file_path": str(self.large)},
            # A plugin's hooks run in the plugin's folder, not the project.
            "cwd": str(self.root),
        }
        return self.payload(**{**defaults, **fields})

    def test_file_read_recall_arrives_as_additional_context(self) -> None:
        output = self.run_hook("file_context.py", self.read())
        self.assertEqual(list(output), ["additional_context"])
        self.assertIn("app/schema.sql", output["additional_context"])
        self.assertIn("moved it", output["additional_context"])
        # Once per file and conversation; then, and for another tool or a
        # file outside the project, the empty object.
        for payload in (
            self.read(),
            self.read(conversation_id="another", tool_name="Shell"),
            self.read(
                conversation_id="another", tool_input={"file_path": "/etc/hosts"}
            ),
        ):
            output = self.run_raw("file_context.py", json.dumps(payload).encode())
            self.assertEqual(output, b"{}", payload)

    def test_saving_is_never_offered_for_a_session_mash_cannot_check(self) -> None:
        # A binary that cites every other host does not read Cursor's
        # sessions by ID, so session start does not ask for a citation.
        self.env["FAKE_SESSIONS"] = "claude-code,codex,copilot,opencode"
        output = self.run_raw("session_start.py", json.dumps(self.payload()).encode())
        self.assertEqual(output, b"{}")
        # One that listed Cursor would be asked, in Cursor's shape.
        self.env["FAKE_SESSIONS"] = "cursor"
        output = self.run_hook("session_start.py", self.payload())
        self.assertEqual(list(output), ["additional_context"])
        self.assertIn("Mash memory:", output["additional_context"])
        self.assertIn('"session_id":"conv-current"', output["additional_context"])

    def test_hooks_fail_open_on_payloads_the_documentation_does_not_promise(
        self,
    ) -> None:
        for script in ("session_start.py", "file_context.py"):
            # No workspace, no conversation, wrong types: still exit 0 with
            # JSON, because the payload is recognisably Cursor's.
            for payload in (
                {"cursor_version": "3.32.4"},
                {"cursor_version": None, "workspace_roots": "nowhere"},
                self.payload(workspace_roots=[str(self.root / "missing")]),
                self.read(tool_input="a string"),
                self.read(tool_input={"file_path": 7}),
            ):
                output = self.run_raw(script, json.dumps(payload).encode())
                self.assertEqual(output, b"{}", (script, payload))
            # Input that is not a payload at all gets no output.
            for stdin in (b"", b"not json", b"[1, 2]", b"null"):
                self.assertEqual(self.run_raw(script, stdin), b"", (script, stdin))


if __name__ == "__main__":
    unittest.main()
