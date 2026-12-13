#!/usr/bin/env python3
"""Tests for the two step counts in summarize.py. Run: python3 bench/waa/scripts/test_summarize.py"""
import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import summarize  # noqa: E402


def batch(report, steps=3):
    return {"verb": "do-steps", "input": json.dumps({"steps": [{"do": "press"}] * steps}), "report": report}


def write_task(root, domain, tid, summary, episodes):
    d = os.path.join(root, domain, tid)
    os.makedirs(d)
    json.dump(dict(summary, domain=domain, id=tid), open(os.path.join(d, "summary.json"), "w", encoding="utf-8"))
    with open(os.path.join(d, "trice-log.jsonl"), "w", encoding="utf-8") as fh:
        for ep in episodes:
            fh.write(json.dumps(ep) + "\n")
    return d


class StepCounts(unittest.TestCase):
    def test_a_batch_counts_the_steps_it_ran(self):
        self.assertEqual(summarize.batch_steps(batch("Did 4 steps in Soffice:\n1. Pressed a.", 4)), 4)
        self.assertEqual(summarize.batch_steps(batch("Did 1 step in Explorer:\n1. Clicked item.", 1)), 1)
        self.assertEqual(summarize.batch_steps(batch("Step 2 is wrong, so Trice did nothing: In Soffice, ...")), 0)
        self.assertEqual(summarize.batch_steps(batch('Expected {"steps": [{"do": ...}]}: unknown variant')), 0)
        self.assertEqual(summarize.batch_steps(batch("Step 3 of 5 did not run: the field is gone.", 5)), 2)
        self.assertEqual(summarize.batch_steps(batch("something else", 3)), 3)

    def test_official_is_model_turns_and_strict_is_every_step_that_ran(self):
        with tempfile.TemporaryDirectory() as root:
            d = write_task(root, "app", "t1", {}, [
                {"pace": {"turns": 7}, "actions": [{"verb": "click"}, batch("Did 4 steps in X:", 4)]},
                {"pace": {"turns": 3}, "actions": [batch("Step 1 is wrong, so Trice did nothing: no")]},
            ])
            self.assertEqual(summarize.step_counts(d), (10, 5))

    def test_turns_are_never_guessed(self):
        with tempfile.TemporaryDirectory() as root:
            d = write_task(root, "app", "t1", {}, [{"actions": [{"verb": "click"}]}])
            self.assertEqual(summarize.step_counts(d), (None, 1))

    def test_the_limit_zeroes_only_the_count_it_is_over(self):
        s = {"evaluator_score": 1.0, "score": 0.0, "step_limit_exceeded": True}
        self.assertEqual(summarize.scored(s, 39, 50), 1.0)
        self.assertEqual(summarize.scored(s, 129, 50), 0.0)
        self.assertEqual(summarize.scored({"score": 0.0}, 10, 50), 0.0)  # crashed: no evaluator score
        self.assertEqual(summarize.scored(s, None, 50), 0.0)  # no count: the recorded score stands


class Summary(unittest.TestCase):
    def test_both_rates_are_reported_from_the_same_artifacts(self):
        with tempfile.TemporaryDirectory() as root:
            shards, out = os.path.join(root, "results"), os.path.join(root, "out")
            many = [batch("Did 12 steps in Soffice:", 12)] * 5
            write_task(shards, "calc", "solved-over-strict",
                       {"evaluator_score": 1.0, "score": 0.0, "step_limit_exceeded": True, "steps": 60},
                       [{"pace": {"turns": 20}, "actions": many}])
            write_task(shards, "calc", "failed", {"evaluator_score": 0.0, "score": 0.0, "final_action": "FAIL"},
                       [{"pace": {"turns": 9}, "actions": [{"verb": "click"}]}])
            selected = os.path.join(root, "tasks.txt")
            open(selected, "w", encoding="utf-8").write("calc solved-over-strict\ncalc failed\ncalc never-ran\n")
            sys.argv = ["summarize.py", shards, selected, out]
            summarize.main()
            res = json.load(open(os.path.join(out, "results.json"), encoding="utf-8"))
            self.assertEqual((res["score_sum"], res["score_sum_strict"], res["tasks_selected"]), (1.0, 0.0, 3))
            row = res["tasks"][0]
            self.assertEqual((row["category"], row["steps_official"], row["steps_strict"]), ("passed", 20, 60))
            self.assertEqual(res["tasks"][2]["category"], "not run")
            self.assertEqual(res["totals"]["all"]["over_strict_step_limit"], 1)
            header = open(os.path.join(out, "tasks.csv"), encoding="utf-8").readline().strip().split(",")
            self.assertIn("score_strict", header)
            self.assertIn("steps_official", header)


if __name__ == "__main__":
    unittest.main()
