"""Exercise question evaluation against the CLI's actual result shape."""

import json
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import question_eval


class Faithful(unittest.TestCase):
    def test_decodes_positional_rows_and_keeps_query_failures_visible(self):
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory)
            question_eval.write(
                out / "runs" / "q1" / "run-0.json",
                {
                    "answer": {
                        "scope": {},
                        "parts": [
                            {
                                "text": "The host is kestrel.",
                                "citations": [
                                    {"message_id": "m1", "quote": "host is kestrel"}
                                ],
                            }
                        ],
                    }
                },
            )
            response = subprocess.CompletedProcess(
                args=[],
                returncode=0,
                stdout=json.dumps(
                    {
                        "columns": [
                            {"name": "dialogue_text", "type": "TEXT"},
                            {"name": "created_at", "type": "TIMESTAMPTZ"},
                        ],
                        "rows": [["The host is kestrel.", "2026-12-01T00:00:00Z"]],
                    }
                ),
            )
            with patch("annotation_eval.subprocess.run", return_value=response):
                question_eval.faithful(out, "mash")
            checked = question_eval.read(out / "faithful.json")[0]
            self.assertTrue(checked["exists"])
            self.assertTrue(checked["quote_matches"])
            with patch(
                "annotation_eval.subprocess.run",
                side_effect=subprocess.CalledProcessError(1, "mash"),
            ), self.assertRaises(subprocess.CalledProcessError):
                question_eval.faithful(out, "mash")


if __name__ == "__main__":
    unittest.main()
