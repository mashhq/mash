"""Planted ground truth: invented chats with known facets, and recovery
scored from annotations of them (here made up, as a perfect and a weak
annotator would write them)."""

from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

import annotation_planted


def stored(message: object) -> str:
    """The id Mash keeps for a planted message: one of its own."""
    return f"stored:{message}"


def answering(
    truth: list[dict[str, object]], facts: list[dict[str, object]]
) -> annotation_planted.Query:
    """A query answering with `facts`, and with each planted chat's messages
    under ids of Mash's own, listed out of order."""

    def query(sql: str) -> list[dict[str, object]]:
        if "FROM messages" not in sql:
            return [dict(row) for row in facts]
        return [
            {
                "chat_id": chat["chat_id"],
                "id": stored(f"{chat['chat_id']}-{place}"),
                "ordinal": 10 + place,
            }
            for chat in truth
            for place in reversed(range(8))
        ]

    return query


def perfect(truth: list[dict[str, object]]) -> list[dict[str, object]]:
    rows: list[dict[str, object]] = []
    for chat in truth:
        chat_id = chat["chat_id"]
        rows.append(
            {
                "chat_id": chat_id,
                "facet": "goal",
                "value": chat["goal"],
                "subject": None,
                "message_id": "x",
            }
        )
        rows.append(
            {
                "chat_id": chat_id,
                "facet": "outcome",
                "value": chat["outcome"],
                "subject": None,
                "message_id": "x",
            }
        )
        for message in chat["friction"]:  # type: ignore[union-attr]
            rows.append(
                {
                    "chat_id": chat_id,
                    "facet": "friction",
                    "value": None,
                    "subject": None,
                    "message_id": stored(message),
                }
            )
        for kind, subject, message in chat["choices"]:  # type: ignore[misc]
            rows.append(
                {
                    "chat_id": chat_id,
                    "facet": "choice",
                    "value": kind,
                    "subject": subject,
                    "message_id": stored(message),
                }
            )
        rows.append(
            {
                "chat_id": chat_id,
                "facet": "topic",
                "value": None,
                "subject": " ".join(chat["topics"]) + " work",
                "message_id": "x",
            }
        )  # type: ignore[arg-type]
    return rows


class PlantedTest(unittest.TestCase):
    def setUp(self) -> None:
        self.directory = tempfile.TemporaryDirectory()
        self.out = Path(self.directory.name)
        annotation_planted.sessions(annotation_planted.plant(8, 374), self.out)
        self.truth = json.loads((self.out / "truth.json").read_text())

    def tearDown(self) -> None:
        self.directory.cleanup()

    def test_planted_chats_are_sessions_with_their_truth(self) -> None:
        files = sorted((self.out / "sessions").glob("*.jsonl"))
        self.assertEqual(len(files), 8)
        records = [json.loads(line) for line in files[0].read_text().splitlines()]
        self.assertEqual(records[0]["type"], "user")
        self.assertTrue(records[0]["timestamp"].endswith("Z"))
        # Each friction moment and choice is a line of the person's.
        uuids = {record["uuid"]: record["type"] for record in records}
        truth = self.truth[0]
        self.assertEqual(uuids[truth["friction"][0]], "user")
        self.assertEqual(uuids[truth["choices"][0][2]], "user")
        self.assertEqual(len({chat["goal"] for chat in self.truth}), 8)

    def test_recovery_is_measured_per_facet(self) -> None:
        report = annotation_planted.recovered(
            self.truth, answering(self.truth, perfect(self.truth))
        )
        for facet in ("annotated", "goal", "outcome", "friction", "choice", "topic"):
            self.assertEqual(report[facet]["recall"], 1.0, facet)
        weak = [
            row
            for row in perfect(self.truth)
            if row["facet"] not in ("friction", "topic")
        ]
        weak.append(
            {
                "chat_id": self.truth[0]["chat_id"],
                "facet": "friction",
                "value": None,
                "subject": None,
                "message_id": "elsewhere",
            }
        )
        report = annotation_planted.recovered(self.truth, answering(self.truth, weak))
        self.assertEqual(report["friction"]["recall"], 0.0)
        self.assertEqual(report["friction"]["beyond_truth"], 1)
        self.assertEqual(report["topic"]["recall"], 0.0)
        self.assertEqual(report["goal"]["recall"], 1.0)

    def test_topic_hierarchy_is_scored_by_work_and_area(self) -> None:
        # Base topics by piece of work, one broad topic per area: perfect.
        rows = []
        for chat in self.truth:
            rows.append(
                {"chat_id": chat["chat_id"], "level": 0, "topic_id": chat["work"]}
            )
            rows.append(
                {"chat_id": chat["chat_id"], "level": 1, "topic_id": chat["area"]}
            )
        report = annotation_planted.topic_recovery(self.truth, lambda _sql: rows)
        self.assertEqual(report["0"]["work"]["purity"], 1.0)
        self.assertEqual(report["1"]["area"]["recall"], 1.0)
        # Every chat under one topic: pure for nothing, complete for all.
        lumped = [{**row, "topic_id": "all"} for row in rows if row["level"] == 0]
        report = annotation_planted.topic_recovery(self.truth, lambda _sql: lumped)
        self.assertEqual(report["0"]["work"]["recall"], 1.0)
        self.assertLess(report["0"]["work"]["purity"], 0.2)


if __name__ == "__main__":
    unittest.main()
