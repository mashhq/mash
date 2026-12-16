"""The annotation evaluation harness against made-up history and verdicts."""

from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

import annotation_eval
import annotation_judging


def rows() -> list[dict[str, object]]:
    made = []
    for agent, count, messages in (
        ("codex", 30, 20),
        ("claude-code", 60, 120),
        ("claude-code", 10, 900),
    ):
        for number in range(count):
            made.append(
                {
                    "node": "desktop",
                    "chat_id": f"{agent}-{messages}-{number}",
                    "agent": agent,
                    "messages": messages,
                    "person": 0 if number == 0 else 3,
                }
            )
    return made


DIALOGUE = [
    {
        "id": "p1",
        "ordinal": 0,
        "role": "user",
        "origin": "person",
        "dialogue_text": "Add a dark settings page in Svelte.",
    },
    {
        "id": "a1",
        "ordinal": 1,
        "role": "assistant",
        "origin": "person",
        "dialogue_text": "The build failed on an import. " * 200,
    },
    {
        "id": "a2",
        "ordinal": 2,
        "role": "assistant",
        "origin": "person",
        "dialogue_text": "Done: the page is dark.",
    },
]


def fake_query(sql: str) -> list[dict[str, object]]:
    if "max(annotator_version)" in sql:
        return [{"node": "desktop", "chat_id": "chat", "version": 2}]
    if "FROM annotations" in sql:
        if "annotator_version = 2" not in sql:
            return []
        facts = [
            ("goal", "build_feature", None, "p1", "p1#0"),
            ("outcome", "done", None, "a2", "p1#1"),
            ("friction", None, None, "a1", "p1#2"),
            ("choice", "technology", "Svelte", "p1", "p1#3"),
            ("topic", None, "dark settings page", "p1", "p1#0 p1#1"),
        ]
        return [
            {
                "node": "desktop",
                "chat_id": "chat",
                "state": "current",
                "model": "fixture/model",
                "annotator_version": 2,
                "reason": None,
                "run_id": "run",
                "input_tokens": 1000,
                "output_tokens": 300,
                "ordinal": ordinal,
                "facet": facet,
                "value": value,
                "subject": subject,
                "statement": "A sentence.",
                "message_id": message,
                "quote": "x",
                "sources": sources,
            }
            for ordinal, (facet, value, subject, message, sources) in enumerate(facts)
        ]
    if "FROM chapter_notes" in sql:
        assert "annotator_version = 2" in sql and "'fixture/model'" in sql
        return [
            {
                "item": f"p1#{ordinal}",
                "chapter": "p1",
                "kind": kind,
                "value": None,
                "subject": None,
                "statement": "A sentence.",
                "message_id": message,
                "cited_by": "person",
                "quote": "x",
            }
            for ordinal, (kind, message) in enumerate(
                [
                    ("sentence", "p1"),
                    ("sentence", "a2"),
                    ("friction", "a1"),
                    ("choice", "p1"),
                ]
            )
        ]
    if "FROM chat_summaries" in sql:
        return [
            {
                "ordinal": 0,
                "statement": "The person asked for a dark page.",
                "sources": "p1#0",
            },
            {"ordinal": 1, "statement": "It was finished.", "sources": "p1#1"},
        ]
    if "FROM annotation_runs" in sql:
        return [
            {
                "id": "run",
                "estimated_input_tokens": 1200,
                "estimated_output_tokens": 900,
                "input_tokens": 1000,
                "output_tokens": 300,
            }
        ]
    if "FROM messages" in sql:
        assert "'chat'" in sql
        return DIALOGUE
    raise AssertionError(sql)


class SampleTest(unittest.TestCase):
    def test_every_stratum_is_drawn_in_proportion_and_silent_chats_are_left_out(
        self,
    ) -> None:
        chosen = annotation_eval.sample(rows(), 20, seed=1)
        self.assertEqual(len(chosen), 20)
        strata = {chat["stratum"] for chat in chosen}
        self.assertEqual(
            strata, {"codex/short", "claude-code/medium", "claude-code/long"}
        )
        self.assertTrue(all(int(str(chat["person"])) > 0 for chat in chosen))
        self.assertEqual(chosen, annotation_eval.sample(rows(), 20, seed=1))

    def test_a_request_names_every_chat_and_the_estimate_when_starting(self) -> None:
        chosen = [{"node": "desktop", "chat_id": "a"}]
        self.assertEqual(
            annotation_eval.dashboard_request(chosen, None),
            {"chats": [{"id": "a", "node": "desktop"}]},
        )
        self.assertEqual(
            annotation_eval.dashboard_request(chosen, "token")["token"], "token"
        )

    def test_literals_are_quoted(self) -> None:
        self.assertEqual(annotation_eval.literal("it's"), "'it''s'")


class JudgingTest(unittest.TestCase):
    def setUp(self) -> None:
        self.directory = tempfile.TemporaryDirectory()
        self.out = Path(self.directory.name)
        chats: list[dict[str, object]] = [
            {
                "node": "desktop",
                "chat_id": "chat",
                "agent": "codex",
                "stratum": "codex/short",
            }
        ]
        self.collected = annotation_eval.collect(fake_query, chats, 2)

    def tearDown(self) -> None:
        self.directory.cleanup()

    def test_packets_carry_the_claims_the_cited_lines_and_a_bounded_dialogue(
        self,
    ) -> None:
        count = annotation_judging.write_packets(self.collected, self.out, 2_000, 100)
        self.assertEqual(count, 1)
        packet = json.loads((self.out / "packets" / "chat-0000.json").read_text())
        self.assertEqual(
            [claim["facet"] for claim in packet["claims"]],
            ["goal", "outcome", "friction", "choice", "topic"],
        )
        self.assertEqual(packet["claims"][4]["sources"], ["p1#0", "p1#1"])
        self.assertEqual(
            [item["item"] for item in packet["notes"]], ["p1#0", "p1#1", "p1#2", "p1#3"]
        )
        self.assertEqual({line["id"] for line in packet["cited"]}, {"p1", "a1", "a2"})
        self.assertEqual(
            len(packet["cited"][1]["text"]), len(DIALOGUE[1]["dialogue_text"])
        )
        self.assertTrue(
            all(
                len(line["text"]) <= 101
                for line in packet["dialogue"]
                if line["by"] == "agent"
            )
        )
        self.assertTrue((self.out / "judge-instructions.md").exists())
        schema = json.loads((self.out / "verdict.schema.json").read_text())
        self.assertIn("claims", schema["required"])
        self.assertIn("notes", schema["required"])
        self.assertEqual(packet["summary"][1]["sources"], ["p1#1"])
        # An outcome resting on an item citing its line names no line.
        self.assertNotIn("line", packet["claims"][1])

    def test_an_outcome_cited_at_an_ending_line_names_it(self) -> None:
        listed = self.collected["chats"]
        assert isinstance(listed, list)
        outcome = listed[0]["annotation"]["facts"][1]
        outcome["sources"] = []
        annotation_judging.write_packets(self.collected, self.out, 2_000, 100)
        packet = json.loads((self.out / "packets" / "chat-0000.json").read_text())
        self.assertEqual(packet["claims"][1]["line"], "a2")
        self.assertNotIn("line", packet["claims"][0])

    def test_a_chat_annotated_only_at_an_older_version_is_not_judged(self) -> None:
        chats: list[dict[str, object]] = [
            {"node": "desktop", "chat_id": "chat", "agent": "codex"}
        ]
        collected = annotation_eval.collect(fake_query, chats, 3)
        listed = collected["chats"]
        assert isinstance(listed, list)
        self.assertIsNone(listed[0]["annotation"])
        self.assertEqual(listed[0]["outdated"], 2)
        self.assertEqual(collected["annotator_version"], 3)
        self.assertEqual(
            annotation_judging.write_packets(collected, self.out, 2_000, 100), 0
        )
        # Packets from an earlier collection skip what is not of the version.
        self.assertEqual(
            annotation_judging.write_packets(self.collected, self.out, 2_000, 100, 3), 0
        )
        self.assertEqual(
            annotation_judging.write_packets(self.collected, self.out, 2_000, 100, 2), 1
        )

    def test_the_current_version_is_the_one_the_service_declares(self) -> None:
        source = self.out / "writer.rs"
        source.write_text("pub(crate) const VERSION: u32 = 7;\n")
        self.assertEqual(annotation_eval.annotator_version(source), 7)
        source.write_text("const OTHER: u32 = 7;\n")
        with self.assertRaises(ValueError):
            annotation_eval.annotator_version(source)
        self.assertGreaterEqual(annotation_eval.annotator_version(), 3)

    def verdict(self, judge: str, friction_ok: bool) -> None:
        verdict = {
            "packet": "chat-0000",
            "judge": judge,
            "notes": [
                {
                    "item": "p1#0",
                    "supported": True,
                    "citation": "right",
                    "failure": None,
                },
                {
                    "item": "p1#1",
                    "supported": friction_ok,
                    "citation": "right",
                    "failure": None if friction_ok else "unsupported",
                },
            ],
            "summary": [
                {
                    "ordinal": 0,
                    "supported": True,
                    "sources_support": "right",
                    "failure": None,
                },
                {
                    "ordinal": 1,
                    "supported": True,
                    "sources_support": "partial",
                    "failure": "unsupported_by_sources",
                },
            ],
            "claims": [
                {
                    "ordinal": 0,
                    "supported": True,
                    "citation": "right",
                    "sources_support": "right",
                    "specific": None,
                    "category_right": True,
                    "failure": None,
                },
                {
                    "ordinal": 1,
                    "supported": True,
                    "citation": "right",
                    "sources_support": "right",
                    "specific": None,
                    "category_right": False,
                    "failure": "wrong_category",
                },
                {
                    "ordinal": 2,
                    "supported": friction_ok,
                    "citation": "right",
                    "sources_support": "right",
                    "specific": None,
                    "category_right": None,
                    "failure": None if friction_ok else "unsupported",
                },
                {
                    "ordinal": 3,
                    "supported": True,
                    "citation": "wrong",
                    "sources_support": "right",
                    "specific": None,
                    "category_right": None,
                    "failure": "wrong_citation",
                },
                {
                    "ordinal": 4,
                    "supported": True,
                    "sources_support": "right",
                    "citation": "right",
                    "category_right": None,
                    "specific": False,
                    "failure": "generic",
                },
            ],
            "missing": [
                {"facet": "choice", "message_id": "p1", "note": "Dark theme only."}
            ],
            "goal_category": "build_feature",
            "outcome_value": "partly",
        }
        path = self.out / "verdicts" / f"chat-0000.{judge}.json"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(verdict))

    def test_scores_name_precision_failures_misses_and_agreement(self) -> None:
        self.verdict("one", friction_ok=True)
        self.verdict("two", friction_ok=False)
        report = annotation_judging.score(self.collected, self.out / "verdicts")
        facets = report["facets"]
        self.assertEqual(facets["goal"]["precision"], 1.0)
        self.assertEqual(facets["outcome"]["precision"], 0.0)
        self.assertEqual(facets["outcome"]["failures"], {"wrong_category": 2})
        self.assertEqual(facets["friction"]["precision"], 0.5)
        self.assertEqual(facets["choice"]["citation_right"], 0.0)
        self.assertEqual(facets["choice"]["missed_per_judged_chat"], 2.0)
        self.assertEqual(report["label_agreement"], {"goal": 1.0, "outcome": 0.0})
        self.assertEqual(facets["topic"]["precision"], 0.0)
        self.assertEqual(facets["topic"]["failures"], {"generic": 2})
        self.assertEqual(facets["goal"]["sources_right"], 1.0)
        self.assertEqual(report["notes"]["sentence"]["precision"], 0.75)
        self.assertEqual(report["summary"], {"sentences_judged": 4, "precision": 0.5})
        self.assertEqual(report["judge_agreement"], 0.8)
        self.assertEqual(report["tokens"]["input_tokens"], 1000)
        self.assertIn("precision", annotation_judging.summary(report))


if __name__ == "__main__":
    unittest.main()
