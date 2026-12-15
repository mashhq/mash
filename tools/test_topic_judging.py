"""Judge packets for topic names, and their scores from verdicts."""

from __future__ import annotations

import unittest

import topic_judging

ASSIGNED = {
    "topics": [
        {
            "id": "top",
            "level": 1,
            "parent_id": None,
            "title": "Search",
            "description": "d",
        },
        {
            "id": "a",
            "level": 0,
            "parent_id": "top",
            "title": "Ranking",
            "description": "d",
        },
        {
            "id": "b",
            "level": 0,
            "parent_id": "top",
            "title": "Qdrant",
            "description": "d",
        },
        {"id": "c", "level": 0, "parent_id": "top", "title": None, "description": None},
    ],
    "phrases": [
        {"phrase": "rank fusion", "path": {"0": "a", "1": "top"}},
        {"phrase": "rank fusion", "path": {"0": "a", "1": "top"}},
        {"phrase": "reranker", "path": {"0": "a", "1": "top"}},
        {"phrase": "payload indexes", "path": {"0": "b", "1": "top"}},
        {"phrase": "unnamed", "path": {"0": "c", "1": "top"}},
    ],
}


class TopicJudgingTest(unittest.TestCase):
    def test_packets_hold_members_and_siblings_of_named_topics(self) -> None:
        packets = topic_judging.packets(topic_judging.from_assignments(ASSIGNED))
        by_topic = {packet["topic"]: packet for packet in packets}
        self.assertEqual(set(by_topic), {"top", "a", "b"})
        self.assertEqual(by_topic["a"]["members"], ["rank fusion", "reranker"])
        self.assertEqual(by_topic["a"]["siblings"], ["Qdrant"])
        self.assertEqual(by_topic["top"]["members"], ["Ranking", "Qdrant"])

    def test_verdicts_are_scored_per_level(self) -> None:
        packets = topic_judging.packets(topic_judging.from_assignments(ASSIGNED))
        verdicts = [
            {"topic": "a", "judge": "j", "specific": 5, "accurate": 4, "misplaced": []},
            {
                "topic": "b",
                "judge": "j",
                "specific": 3,
                "accurate": 2,
                "misplaced": ["payload indexes"],
            },
            {
                "topic": "top",
                "judge": "j",
                "specific": 2,
                "accurate": 5,
                "misplaced": [],
            },
        ]
        report = topic_judging.score(packets, verdicts)
        self.assertEqual(report["0"]["specific"], 4.0)
        self.assertEqual(report["0"]["accurate_names"], 0.5)
        self.assertEqual(report["0"]["misplaced_members"], round(1 / 3, 4))
        self.assertEqual(report["1"]["verdicts"], 1)


if __name__ == "__main__":
    unittest.main()
