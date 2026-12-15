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
                    {"phrase": phrase, "path": {"0": labels[base], "1": labels[top]}}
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
        lumped = topic_planted.score(self.planted, self.assigned("one", "one"))
        self.assertEqual(lumped["levels"]["0"]["subtopics"]["recall"], 1.0)
        self.assertLess(lumped["levels"]["0"]["subtopics"]["purity"], 0.2)


if __name__ == "__main__":
    unittest.main()
