"""The question ladder's evaluation scoring, without a dashboard."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))

import question_planted
import question_score as score


def answer(state="answered", rung=1, figures=(), parts=(), cost=0.01, corrected=False, steps=None):
    return {
        "header": {"state": state},
        "steps": steps or [{"rung": rung, "state": "done", "figures": [{"value": value} for value in figures]}],
        "parts": list(parts),
        "spend": {"cost_usd": cost, "plan_corrected": corrected},
        "plan": {"steps": [{"id": "a"}]},
    }


class Routing(unittest.TestCase):
    def test_outcome_accuracy_rung_regret_and_validity(self):
        bank = {"questions": [
            {"id": "q1", "outcome": "answer", "cheapest_rung": 1},
            {"id": "q2", "outcome": "unanswerable", "cheapest_rung": 5},
        ]}
        runs = {"q1": [answer(rung=3, cost=0.03), answer(rung=1, cost=0.01, corrected=True)], "q2": [answer(state="unanswerable", rung=0)]}
        found = score.routing(bank, runs)
        self.assertEqual(found["outcome_accuracy"], 1.0)
        self.assertEqual(found["rung_regret_mean"], 1.0)
        self.assertEqual(found["rung_regret_above_zero"], 1)
        self.assertAlmostEqual(found["plan_valid_without_correction"], 2 / 3)

    def test_saved_matching_counts_false_matches_against_precision(self):
        found = score.saved_precision([
            {"expected": True, "matched": True},
            {"expected": False, "matched": True},
            {"expected": False, "matched": False},
        ])
        self.assertEqual(found["precision"], 0.5)
        self.assertEqual(found["false_matches"], 1)


class Correctness(unittest.TestCase):
    def test_figures_hold_the_reference_within_rounding(self):
        self.assertTrue(score.correct_numbers(answer(figures=[41.46, 3]), [41.5, 3]))
        self.assertFalse(score.correct_numbers(answer(figures=[40]), [41.5]))
        self.assertIsNone(score.correct_numbers(answer(), []))

    def test_wrong_answers_cost_more_than_abstaining(self):
        verdicts = ["right", "abstained", "wrong"]
        self.assertAlmostEqual(score.penalised(verdicts, 1), 0.0)
        self.assertAlmostEqual(score.penalised(verdicts, 10), -3.0)
        item = {"outcome": "unanswerable"}
        self.assertEqual(score.verdict(item, answer(state="unanswerable"), None), "abstained")
        self.assertEqual(score.verdict(item, answer(), None), "wrong")

    def test_numbers_in_prose_need_a_figure_or_a_quote(self):
        found = answer(figures=[41.5], parts=[{"text": "41.5 minutes over 37 runs, in v4", "citations": [{"quote": "the 37 runs"}]}])
        self.assertEqual(score.unsupported_numbers(found), [])
        loose = answer(figures=[41.5], parts=[{"text": "about 50 minutes", "citations": []}])
        self.assertEqual(score.unsupported_numbers(loose), ["50.0"])


class Stability(unittest.TestCase):
    def test_flags_changed_outcomes_and_regressions(self):
        runs = {"q1": [answer(), answer(state="clarify")], "q2": [answer()]}
        found = score.stability(runs, {"q2": ["right"]}, {"q2": ["wrong"]})
        self.assertEqual(found["unstable"], ["q1"])
        self.assertEqual(found["previously_right_now_wrong"], ["q2"])


class Planted(unittest.TestCase):
    def test_the_planted_history_holds_what_its_truth_says(self):
        chats, truth = question_planted.plant()
        self.assertEqual(len(truth["stack"]["projects"]), 7)
        self.assertEqual(len(truth["needles"]), 10)
        names = [chat.name for chat in sorted(chats, key=lambda chat: chat.clock, reverse=True)]
        older = [needle for needle in truth["needles"] if needle["older"]]
        self.assertTrue(all(names.index(needle["chat"]) >= 12 for needle in older))
        found = question_planted.score({"parts": [{"text": "You lean towards PostgreSQL.", "citations": [{"message_id": truth["stack"]["messages"][0]}]}]}, "stack", truth)
        self.assertEqual(found["recall"], 1.0)
        self.assertEqual(found["citation_precision"], 1.0)

    def test_the_planted_history_ends_before_today_and_lies_within_a_year(self):
        now = 1_797_500_000
        chats, _ = question_planted.plant(question_planted.default_start(now))
        latest = max(line["at"] for chat in chats for line in chat.lines)
        earliest = min(line["at"] for chat in chats for line in chat.lines)
        self.assertLess(latest, now)
        self.assertGreater(latest, now - 14 * question_planted.DAY)
        self.assertGreater(earliest, now - 366 * question_planted.DAY)

    def test_cited_messages_are_matched_to_planted_lines_by_place(self):
        chats, truth = question_planted.plant(question_planted.default_start(1_797_500_000))
        decoy = next(chat for chat in chats if chat.name == "decoy-0")
        rows = [{"chat_id": "decoy-0", "id": f"mash{place}", "ordinal": place * 10} for place in range(len(decoy.lines))]
        planted = question_planted.planted_messages(["decoy-0"], lambda sql: rows if "decoy-0" in sql else [])
        place = int(truth["decoy"]["messages"][0].rsplit("-", 1)[1])
        answer = {"parts": [{"text": "You rejected MongoDB.", "citations": [{"chat_id": "decoy-0", "message_id": f"mash{place}"}]}]}
        found = question_planted.score(answer, "decoy", truth, planted=planted)
        self.assertEqual(found["recall"], 1.0)
        self.assertEqual(found["citation_precision"], 1.0)
        # Unmapped, Mash's id is not a planted one.
        self.assertEqual(question_planted.score(answer, "decoy", truth)["recall"], 0.0)

    def test_rung4_scores_needles_and_the_relevance_test(self):
        needles = [{"message": "m1", "chat": "c1"}]
        found = score.rung4(needles, [{"chat_id": "c1", "relevant": True}, {"chat_id": "c2", "relevant": True}], ["m1", "m9"], 0.02)
        self.assertEqual(found["needle_recall"], 1.0)
        self.assertEqual(found["citation_precision"], 0.5)
        self.assertEqual(found["test_precision"], 0.5)
        self.assertEqual(found["test_recall"], 1.0)


if __name__ == "__main__":
    unittest.main()
