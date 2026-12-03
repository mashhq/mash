"""Mash's OpenCode plugin (`plugins/mash/opencode/index.js`), run in Node
against a stand-in for OpenCode's plugin context and stand-in hook scripts:
which hooks it registers, what it passes the scripts, and where their answers
go. Skipped where Node is not installed.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

PLUGIN = Path(__file__).resolve().parents[2] / "opencode" / "index.js"

# Answers with the payload it was given, so a test sees both directions.
ECHO = """
import json, sys
payload = json.load(sys.stdin)
text = "{name}: " + json.dumps(payload, sort_keys=True)
print(json.dumps({{"hookSpecificOutput": {{"additionalContext": text}}}}))
"""

HARNESS = """
const plugin = (await import(process.argv[2])).default;
const hooks = {};
const added = [];
const editor = { get: () => undefined, add: (skill) => added.push(skill) };
const register = (prefix) => async (name, callback) => {
  hooks[prefix + name] = callback;
};
const context = {
  location: { directory: process.argv[3] },
  skill: { transform: async (edit) => edit(editor) },
  session: { hook: register("") },
  tool: { hook: register("tool.") },
};
await plugin.setup(context);
const after = hooks["tool.execute.after"];
const done = (tool, path, content) => ({
  tool,
  status: "completed",
  sessionID: "ses_1",
  input: { path },
  result: { content },
});
const prompt = { sessionID: "ses_1", prompt: { text: "what did we decide?" } };
await hooks.prompt(prompt);
const first = { sessionID: "ses_1", system: [{ type: "text", text: "core" }] };
await hooks.context(first);
const again = { sessionID: "ses_1", system: [] };
await hooks.context(again);
const other = { sessionID: "ses_2", system: [] };
await hooks.context(other);
await hooks.prompt({ sessionID: "ses_1", prompt: { text: "and then?" } });
const second = { sessionID: "ses_1", system: [] };
await hooks.context(second);
const read = done("read", "notes.md", "file text");
await after(read);
const parts = done("read", "/abs/notes.md", [{ type: "text", text: "x" }]);
await after(parts);
const failed = { ...done("read", "notes.md"), status: "error" };
delete failed.result;
await after(failed);
const shell = done("shell", "notes.md", "out");
await after(shell);
const seen = { id: plugin.id, added, prompt, first, again, other, second };
console.log(JSON.stringify({ ...seen, read, parts, failed, shell }));
"""


@unittest.skipUnless(shutil.which("node"), "Node is not installed")
class OpenCode(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name).resolve()
        self.bundle = self.root / "bundle"
        hooks = self.bundle / "hooks"
        hooks.mkdir(parents=True)
        (hooks / "python.sh").write_text('exec python3 "$@"\n')
        for name in ("session_start", "prompt_recall", "file_context"):
            (hooks / f"{name}.py").write_text(ECHO.format(name=name))
        skill = self.bundle / "skills" / "mash-show-memory"
        skill.mkdir(parents=True)
        (skill / "SKILL.md").write_text(
            "---\nname: mash-show-memory\ndescription: Show what Mash holds.\n---\n"
            "\n# Recall\n"
        )
        (self.root / "harness.mjs").write_text(HARNESS)

    def run_plugin(self, bundle: Path) -> dict:
        result = subprocess.run(
            ["node", str(self.root / "harness.mjs"), PLUGIN.as_uri(), str(self.root)],
            env={**os.environ, "MASH_OPENCODE_BUNDLE": str(bundle)},
            capture_output=True,
            text=True,
            timeout=60,
            check=True,
        )
        return json.loads(result.stdout)

    def test_skills_and_recall_reach_opencode(self) -> None:
        seen = self.run_plugin(self.bundle)
        self.assertEqual(seen["id"], "mash")
        (skill,) = seen["added"]
        self.assertEqual(
            (skill["id"], skill["name"], skill["description"]),
            ("mash-show-memory", "mash-show-memory", "Show what Mash holds."),
        )
        self.assertEqual(skill["content"], "\n# Recall\n")
        self.assertEqual(
            skill["path"], str(self.bundle / "skills/mash-show-memory/SKILL.md")
        )

        # The stored prompt is left as the person wrote it.
        self.assertEqual(seen["prompt"]["prompt"], {"text": "what did we decide?"})
        # The turn's model calls carry session recall and the prompt's, each
        # script having been given the session, the project and the prompt.
        core, added = seen["first"]["system"]
        self.assertEqual(core, {"type": "text", "text": "core"})
        opening, recall = added["text"].split("\n\n")
        start = json.loads(opening.removeprefix("session_start: "))
        self.assertEqual(
            start,
            {
                "cwd": str(self.root),
                "hook_event_name": "SessionStart",
                "mash_host": "opencode",
                "session_id": "ses_1",
            },
        )
        asked = json.loads(recall.removeprefix("prompt_recall: "))
        self.assertEqual(asked["prompt"], "what did we decide?")
        self.assertEqual(asked["hook_event_name"], "UserPromptSubmit")
        # Every call of the turn carries the same text; another session none.
        self.assertEqual(seen["again"]["system"], [added])
        self.assertEqual(seen["other"]["system"], [])
        # The next turn has its own prompt's recall and no second opening.
        (later,) = seen["second"]["system"]
        self.assertTrue(later["text"].startswith("prompt_recall: "), later)
        self.assertIn("and then?", later["text"])

        # A read's note follows what was read, with the path made absolute.
        text = seen["read"]["result"]["content"]
        self.assertTrue(text.startswith("file text\n\nfile_context: "), text)
        told = json.loads(text.split("file_context: ", 1)[1])
        self.assertEqual(told["tool_input"], {"file_path": str(self.root / "notes.md")})
        self.assertEqual(told["tool_name"], "Read")
        kept, note = seen["parts"]["result"]["content"]
        self.assertEqual(kept, {"type": "text", "text": "x"})
        self.assertIn('"file_path": "/abs/notes.md"', note["text"])
        # A failed read and another tool are left alone.
        self.assertNotIn("result", seen["failed"])
        self.assertEqual(seen["shell"]["result"], {"content": "out"})

    def test_a_missing_bundle_adds_nothing_and_does_not_throw(self) -> None:
        seen = self.run_plugin(self.root / "absent")
        self.assertEqual(seen["added"], [])
        self.assertEqual(seen["first"]["system"], [{"type": "text", "text": "core"}])
        self.assertEqual(seen["read"]["result"], {"content": "file text"})


if __name__ == "__main__":
    unittest.main()
