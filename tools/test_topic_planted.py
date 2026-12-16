"""The synthetic check of topics: planted chats from known subtopics, and
recovery scored per level from what a pipeline assigned (here made up)."""

from __future__ import annotations

import unittest

import topic_planted


class TopicPlantedTest(unittest.TestCase):
    def setUp(self) -> None:
        self.planted = topic_planted.plant(120, 374)
        self.truth = topic_planted.labels(self.planted)

    def assigned(self, base: str, top: str) -> dict[str, object]:
        """Every kept phrase given topics named by its planted labels."""
        phrases = []
        for chat in self.planted:
            if chat["held_out"]:
                continue
            for phrase in chat["phrases"]:  # type: ignore[union-attr]
                subtopic, area = self.truth[phrase]
                labels = {"subtopic": subtopic, "area": area, "one": "one"}
                phrases.append(
                    {
                        "chat_id": chat["chat_id"],
                        "phrase": phrase,
                        "path": {"0": labels[base], "1": labels[top]},
                    }
                )
        held = [
            {"phrase": phrase, "joined": self.truth[phrase][0]}
            for chat in self.planted
            if chat["held_out"]
            for phrase in chat["phrases"]  # type: ignore[union-attr]
        ]
        return {"phrases": phrases, "held_out": held}

    def test_planted_chats_hold_out_a_fifth_with_new_wordings(self) -> None:
        held = [chat for chat in self.planted if chat["held_out"]]
        self.assertTrue(0.1 < len(held) / len(self.planted) < 0.3)
        kept = {
            phrase
            for chat in self.planted
            if not chat["held_out"]
            for phrase in chat["phrases"]  # type: ignore[union-attr]
        }
        late = {
            words[-1]
            for subs in topic_planted.AREAS.values()
            for words in subs.values()
        }
        self.assertFalse(kept & late)
        for chat in self.planted:
            self.assertGreaterEqual(len(chat["phrases"]), 2)  # type: ignore[arg-type]

    def test_recovery_is_scored_per_level(self) -> None:
        perfect = topic_planted.score(self.planted, self.assigned("subtopic", "area"))
        self.assertEqual(perfect["levels"]["0"]["subtopics"]["purity"], 1.0)
        self.assertEqual(perfect["levels"]["0"]["subtopics"]["recall"], 1.0)
        self.assertEqual(perfect["levels"]["1"]["areas"]["purity"], 1.0)
        self.assertEqual(perfect["joining"]["all"]["joined_to_own_subtopic"], 1.0)
        self.assertEqual(perfect["left_out"], 0)
        # A phrase left in no topic counts against its subtopic's recall.
        assigned = self.assigned("subtopic", "area")
        rows = assigned["phrases"]
        assert isinstance(rows, list)
        dropped = rows.pop()
        partial = topic_planted.score(self.planted, assigned)
        self.assertEqual(partial["left_out"], 1)
        self.assertEqual(partial["levels"]["0"]["subtopics"]["purity"], 1.0)
        self.assertLess(partial["levels"]["0"]["subtopics"]["recall"], 1.0)
        self.assertTrue(dropped["phrase"])
        lumped = topic_planted.score(self.planted, self.assigned("one", "one"))
        self.assertEqual(lumped["levels"]["0"]["subtopics"]["recall"], 1.0)
        self.assertLess(lumped["levels"]["0"]["subtopics"]["purity"], 0.2)

    def test_subject_merging_is_scored_over_pairs_of_spellings(self) -> None:
        exact = {
            "subjects": [
                {"variant": "pg", "subject_id": "postgres"},
                {"variant": "Postgres", "subject_id": "postgres"},
                {"variant": "Svelte", "subject_id": "svelte"},
                {"variant": "SvelteKit", "subject_id": "svelte"},
                {"variant": "Redis", "subject_id": "redis"},
                {"variant": "redis", "subject_id": "redis-two"},
            ],
            "held_out_subjects": [{"variant": "PostgreSQL", "joined": "postgres"}],
        }
        report = topic_planted.subject_scores(exact)
        # pg+Postgres right, Svelte+SvelteKit wrong; Redis+redis missed.
        self.assertEqual(report["pair_precision"], 0.5)
        self.assertEqual(report["pair_recall"], 0.5)
        self.assertEqual(report["merged_by_mistake"], ["Svelte + SvelteKit"])
        self.assertEqual(report["held_out"]["joined_to_its_thing"], 1)
        for chat in self.planted:
            self.assertTrue(1 <= len(chat["subjects"]) <= 3)  # type: ignore[arg-type]


if __name__ == "__main__":
    unittest.main()
