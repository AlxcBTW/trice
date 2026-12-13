"""Runs Trice on a list of Windows Agent Arena tasks and scores each with
WAA's own evaluator. Replaces run.py + lib_run_single.py for this agent; the
environment (DesktopEnv), the task configs and the evaluators are WAA's,
unchanged. Lives in the client folder next to run.py.

Per task it writes, under <result_dir>/<domain>/<id>/:
  summary.json   what happened: the evaluator's score, what Trice said, time, tokens
  result.txt     the evaluator's score (WAA's own format)
  trice-out.txt  everything `trice do` printed
  trice-err.txt  its error output
  trice-log.jsonl  Trice's episode log for the task
  before.png / after.png  the screen before Trice started and after it ended
"""
import argparse
import datetime
import json
import logging
import os
import re
import sys
import time
import traceback

import requests

from desktop_env.envs.desktop_env import DesktopEnv
from mm_agents.trice.agent import TriceAgent

logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(name)s: %(message)s")
logger = logging.getLogger("desktopenv.trice-run")


STEP_LIMIT = 50
# An answer from the model service that is an error, not an answer. Such rows are failures,
# reported on their own so they are not read as the agent's mistakes.
API_ERROR = re.compile(r"API error|overloaded_error|rate_limit_error|invalid x-api-key|authentication_error|status (?:4\d\d|5\d\d)|HTTP (?:4\d\d|5\d\d)", re.I)


def count_steps(trice_log):
    """Steps as the protocol counts them, in both ways: (verb calls, atomic actions).
    A verb call is one step; a do-steps batch is one verb call that holds up to 12 steps,
    and each of those counts on its own. The limit is enforced on the atomic count, the
    stricter one; both are recorded. The model-turn limit is compiled into Trice (40 turns
    plus 8 for its own check) and checked at build time."""
    calls = atomic = 0
    for line in (trice_log or "").splitlines():
        try:
            actions = json.loads(line).get("actions", [])
        except ValueError:
            continue
        for action in actions:
            calls += 1
            n = 1
            if action.get("verb") == "do-steps":
                try:
                    n = max(1, len(json.loads(action.get("input") or "{}").get("steps", [])))
                except (ValueError, AttributeError):
                    n = 1
            atomic += n
    return calls, atomic


def wait_for_server(ip: str, minutes: int = 20) -> None:
    deadline = time.time() + minutes * 60
    while time.time() < deadline:
        try:
            if requests.get(f"http://{ip}:5000/probe", timeout=7).status_code == 200:
                return
        except Exception:  # noqa: BLE001
            pass
        time.sleep(5)
    raise RuntimeError("the WAA server in the VM did not answer")


def save(path: str, data) -> None:
    if not data:
        return
    mode = "wb" if isinstance(data, bytes) else "w"
    with open(path, mode, **({} if mode == "wb" else {"encoding": "utf-8"})) as f:
        f.write(data)


def run_task(env, agent, base_dir, domain, example_id, out_dir):
    os.makedirs(out_dir, exist_ok=True)
    with open(os.path.join(base_dir, "examples", domain, f"{example_id}.json"), encoding="utf-8") as f:
        example = json.load(f)
    instruction = example["instruction"]
    infeasible = example["evaluator"]["func"] == "infeasible"
    summary = {
        "trice_commit": os.environ.get("TRICE_COMMIT", "unknown"),
        "domain": domain,
        "id": example_id,
        "instruction": instruction,
        "infeasible_task": infeasible,
        "started": datetime.datetime.utcnow().isoformat() + "Z",
    }
    t0 = time.time()
    agent.reset()
    try:
        obs = env.reset(task_config=example)
        save(os.path.join(out_dir, "before.png"), env._get_screenshot())
        t_agent = time.time()
        _response, actions, logs, _ = agent.predict(instruction, obs)
        summary["agent_seconds"] = round(time.time() - t_agent, 1)
        final = actions[-1]
        env.step(final, 1)  # records DONE or FAIL, the evaluator's input
        save(os.path.join(out_dir, "after.png"), env._get_screenshot())
        save(os.path.join(out_dir, "trice-out.txt"), logs.get("out"))
        save(os.path.join(out_dir, "trice-err.txt"), logs.get("err"))
        save(os.path.join(out_dir, "trice-log.jsonl"), logs.get("trice_log"))
        out_text = (logs.get("out") or "") + (logs.get("err") or "") + (logs.get("trice_log") or "")
        summary.update(
            # Every consent prompt is answered yes from stdin; counted so a hidden one is seen.
            consents_asked=(logs.get("out") or "").count("Type yes to go ahead"),
            # Windows refusing to bring a window to the front: the harness case, not a Trice mistake.
            activation_failure="could not be brought to the front" in out_text,
            final_action=final,
            fail_returned=(final == "FAIL"),
            api_error=bool(API_ERROR.search(out_text)),
            reason=logs.get("reason"),
            trice_result=logs.get("result"),
            tokens=logs.get("tokens"),
        )
        calls, steps = count_steps(logs.get("trice_log"))
        summary["verb_calls"] = calls
        summary["steps"] = steps  # atomic actions: the number the limit is enforced on
        score = env.evaluate()
        summary["evaluator_score"] = float(score)
        if steps > STEP_LIMIT:
            # The step limit is part of the protocol: a run over it does not count.
            summary["step_limit_exceeded"] = True
            score = 0.0
        summary["score"] = float(score)
        # Diagnostic only, never reported as the score: what the evaluator says
        # about the final state when Trice's own "not done" is ignored.
        if final == "FAIL" and not infeasible and float(score) == 0.0 and "infeasible" not in (logs.get("reason") or ""):
            try:
                env.action_history[-1] = "DONE"
                summary["state_score_if_done"] = float(env.evaluate())
            except Exception as e:  # noqa: BLE001
                summary["state_score_if_done"] = f"error: {e}"
        save(os.path.join(out_dir, "result.txt"), f"{score}\n")
    except Exception as e:  # noqa: BLE001
        summary["score"] = 0.0
        summary["harness_error"] = f"{type(e).__name__}: {e}"
        summary["traceback"] = traceback.format_exc()
        logger.error("harness error in %s/%s: %s", domain, example_id, e)
        # A task with a harness error has no result.txt: a rerun picks it up.
    summary["seconds"] = round(time.time() - t0, 1)
    save(os.path.join(out_dir, "summary.json"), json.dumps(summary, indent=2, ensure_ascii=False))
    return summary


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--tasks", required=True, help="JSON file: {domain: [example ids]}")
    ap.add_argument("--result_dir", required=True)
    ap.add_argument("--trice_zip", default="")
    ap.add_argument("--model", default="claude-opus-5-5")
    ap.add_argument("--cap_seconds", type=int, default=600)
    ap.add_argument("--dry", action="store_true", help="do not start Trice: send DONE at once")
    ap.add_argument("--emulator_ip", default="20.20.20.21")
    ap.add_argument("--config_base_dir", default="evaluation_examples_windows")
    args = ap.parse_args()

    with open(args.tasks, encoding="utf-8") as f:
        tasks = json.load(f)
    wait_for_server(args.emulator_ip)
    agent = TriceAgent(
        emulator_ip=args.emulator_ip,
        model=args.model,
        cap_seconds=args.cap_seconds,
        trice_zip=args.trice_zip,
        run_trice=not args.dry,
    )
    env = DesktopEnv(
        action_space="code_block",
        screen_size=(1440, 900),
        headless=True,
        require_a11y_tree=False,
        emulator_ip=args.emulator_ip,
    )
    done = 0
    for domain, ids in tasks.items():
        for example_id in ids:
            out_dir = os.path.join(args.result_dir, domain, example_id)
            if os.path.exists(os.path.join(out_dir, "result.txt")):
                continue
            logger.info("=== %s / %s", domain, example_id)
            s = run_task(env, agent, args.config_base_dir, domain, example_id, out_dir)
            logger.info("=== %s / %s: score %s, %s s", domain, example_id, s.get("score"), s.get("seconds"))
            done += 1
    logger.info("ran %d tasks", done)
    return 0


if __name__ == "__main__":
    sys.exit(main())
