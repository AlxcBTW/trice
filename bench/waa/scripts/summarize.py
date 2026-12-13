#!/usr/bin/env python3
"""Merges the per-task summaries of all shards into results.json, results.md and tasks.csv.

usage: summarize.py <shards dir> <selected tasks> <out dir>
  <selected tasks>: a JSON object {domain: [ids]}, the matrix JSON of select_tasks.py, or a
                    text file with one "domain id" per line (local runs)
  env: COMMIT, MODEL, STEP_LIMIT, SELECTION, DRY,
       PRICE_IN, PRICE_OUT, PRICE_CACHED (USD per million tokens; default 4, 20 and 0.2, the
         claude-opus-5-5 prices; uncached input is billed at PRICE_IN, so the cost is an estimate),
       WAA_EXAMPLES (the examples folder of WAA, to know which tasks are infeasible even when
         a task has no result), DEV_SET (file with the development-set ids; default dev_set.txt
         next to this folder)

Every selected task counts. One that crashed, never started or has no result
is a failure with its reason, not a dropped row.

Two step counts, both from Trice's own log next to each summary.json:
  official  WAA's step: in WAA's lib_run_single.py one agent.predict() call, which may hold
            several actions, is one step. For Trice that is one model turn (pace.turns).
  strict    every verb call is a step, and every step a do-steps batch actually ran counts on
            its own (a rejected batch ran none; a stopped one ran the steps before the stop).
`score` uses the official count, `score_strict` the strict one; both use WAA's evaluator score.
The harness enforced the strict count while the run was going (summary.json `score`); both scores
are recomputed here from the same artifacts, so no task is rerun.
"""
import collections
import csv
import datetime
import glob
import json
import os
import re
import sys

DID = re.compile(r"^Did (\d+) steps? ")
STOPPED = re.compile(r"^Step (\d+) of \d+ did not run")
REJECTED = re.compile(r"^(Step \d+ is wrong, so Trice did nothing|Expected \{|Trice did nothing)")


def batch_steps(action):
    """The UI steps one do-steps call actually ran, read from its report."""
    report = action.get("report") or ""
    m = DID.match(report)
    if m:
        return int(m.group(1))
    if REJECTED.match(report):
        return 0
    m = STOPPED.match(report)
    if m:
        return int(m.group(1)) - 1
    try:
        return len(json.loads(action.get("input") or "{}").get("steps", []))
    except (ValueError, AttributeError):
        return 1


def step_counts(task_dir):
    """(official, strict) steps of one task from its trice-log.jsonl; None where unknown.
    Official is None when an episode has no recorded turns: it is never guessed."""
    path = os.path.join(task_dir, "trice-log.jsonl")
    if not os.path.exists(path):
        return None, None
    official, strict = 0, 0
    for line in open(path, encoding="utf-8"):
        try:
            ep = json.loads(line)
        except ValueError:
            continue
        turns = (ep.get("pace") or {}).get("turns")
        official = None if official is None or turns is None else official + turns
        for a in ep.get("actions") or []:
            strict += batch_steps(a) if a.get("verb") == "do-steps" else 1
    return official, strict


def scored(s, steps, limit):
    """WAA's evaluator score, or 0 above the step limit. Without an evaluator score (a task that
    crashed) or without a step count, the score the harness recorded stands."""
    if s is None:
        return 0.0
    ev = s.get("evaluator_score")
    if ev is None or steps is None:
        return float(s.get("score", 0))
    return 0.0 if steps > limit else float(ev)


def load_selected(path):
    text = open(path, encoding="utf-8").read()
    if not text.lstrip().startswith(("{", "[")):
        out = collections.OrderedDict()
        for line in text.splitlines():
            if line.strip():
                dom, tid = line.split(None, 1)
                out.setdefault(dom, []).append(tid.strip())
        return out
    data = json.loads(text, object_pairs_hook=collections.OrderedDict)
    if "include" in data:
        out = collections.OrderedDict()
        for shard in data["include"]:
            for dom, ids in json.loads(shard["tasks"], object_pairs_hook=collections.OrderedDict).items():
                out.setdefault(dom, []).extend(ids)
        return out
    return data


def load_dev_set():
    path = os.environ.get("DEV_SET") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "dev_set.txt")
    if not os.path.exists(path):
        return set()
    return {l.strip() for l in open(path, encoding="utf-8") if l.strip() and not l.startswith("#")}


def is_infeasible(domain, tid, s):
    if s is not None and "infeasible_task" in s:
        return bool(s["infeasible_task"])
    root = os.environ.get("WAA_EXAMPLES")
    if root:
        try:
            ex = json.load(open(os.path.join(root, domain, tid + ".json"), encoding="utf-8"))
            return ex["evaluator"]["func"] == "infeasible"
        except (OSError, KeyError, ValueError):
            pass
    return None


def category(s, score, official, limit):
    """The category under the official count; `score` is the official score."""
    if s is None:
        return "not run", "no result: the task crashed or never started"
    if s.get("harness_error"):
        return "harness error", s["harness_error"]
    if official is not None and official > limit:
        return "over step limit", f"{official} model turns"
    if score >= 1.0 - 1e-9:
        return "passed", s.get("reason") or ""
    if s.get("api_error"):
        return "api error", (s.get("reason") or "") + " (the model service answered with an error; counted as a failure)"
    if s.get("activation_failure"):
        return "failed: window activation refused", (s.get("reason") or "") + " (Windows refused to bring a window to the front)"
    r = (s.get("trice_result") or {})
    reason = s.get("reason") or ""
    if r.get("timed_out"):
        return "timed out", reason
    if s.get("final_action") == "FAIL":
        if "infeasible" in reason:
            return "failed: said infeasible", reason
        extra = ""
        if s.get("state_score_if_done") not in (None, 0.0):
            extra = f" (the final state would have scored {s['state_score_if_done']})"
        return "failed: Trice reported not done", reason + extra
    return "failed: wrong final state", reason


def main():
    shards, selected_file, out = sys.argv[1:4]
    selected = load_selected(selected_file)
    dev = load_dev_set()
    limit = int(os.environ.get("STEP_LIMIT", "50"))
    found = {}
    for path in glob.glob(os.path.join(shards, "**", "summary.json"), recursive=True):
        s = json.load(open(path, encoding="utf-8"))
        found[(s["domain"], s["id"])] = (s, os.path.dirname(path))
    pin = float(os.environ.get("PRICE_IN") or 4)
    pout = float(os.environ.get("PRICE_OUT") or 20)
    pcache = float(os.environ.get("PRICE_CACHED") or 0.2)
    rows, per_domain = [], collections.defaultdict(lambda: [0, 0.0, 0.0])
    tok_in = tok_out = 0
    for domain, ids in selected.items():
        for tid in ids:
            s, task_dir = found.get((domain, tid), (None, None))
            official, strict = step_counts(task_dir) if task_dir else (None, None)
            score = scored(s, official, limit)
            score_strict = scored(s, strict, limit)
            cat, why = category(s, score, official, limit)
            tk = (s or {}).get("tokens") or {}
            tok_in += tk.get("input", 0)
            tok_out += tk.get("output", 0)
            t_in, t_cached, t_out = tk.get("input", 0), tk.get("cached", 0), tk.get("output", 0)
            cost_task = round((max(t_in - t_cached, 0) * pin + t_cached * pcache + t_out * pout) / 1e6, 4)
            per_domain[domain][0] += 1
            per_domain[domain][1] += score
            per_domain[domain][2] += score_strict
            rows.append({
                "domain": domain, "id": tid, "instruction": (s or {}).get("instruction", ""),
                "score": score, "score_strict": score_strict, "category": cat, "cause": why,
                "seconds": (s or {}).get("seconds"), "agent_seconds": (s or {}).get("agent_seconds"),
                "steps_official": official, "steps_strict": strict,
                "steps": (s or {}).get("steps"), "tokens": tk,
                "state_score_if_done": (s or {}).get("state_score_if_done"),
                "consents_asked": (s or {}).get("consents_asked"), "activation_failure": (s or {}).get("activation_failure"),
                "feasible": None if is_infeasible(domain, tid, s) is None else not is_infeasible(domain, tid, s),
                "dev_set": tid in dev, "verb_calls": (s or {}).get("verb_calls"), "cost_usd": cost_task,
                "tokens_cached": t_cached, "final_action": (s or {}).get("final_action"),
                "fail_returned": (s or {}).get("fail_returned"), "api_error": bool((s or {}).get("api_error")),
                "trice_commit": (s or {}).get("trice_commit"),
            })
    n = len(rows)
    total = sum(r["score"] for r in rows)
    total_strict = sum(r["score_strict"] for r in rows)
    cost = round(sum(r["cost_usd"] for r in rows), 2)
    csv_path = os.path.join(out, "tasks.csv")
    os.makedirs(out, exist_ok=True)
    cols = ["task_id", "app", "feasible", "dev_set", "score", "score_strict", "steps_official", "steps_strict",
            "steps", "verb_calls", "tokens_in", "tokens_cached", "tokens_out", "cost_usd", "seconds", "final_action",
            "fail_returned", "api_error", "activation_failure", "trice_commit"]
    with open(csv_path, "w", encoding="utf-8", newline="") as fh:
        w = csv.writer(fh, lineterminator="\n")
        w.writerow(cols)
        for r in rows:
            vals = [r["id"], r["domain"], r["feasible"], r["dev_set"], r["score"], r["score_strict"],
                    r["steps_official"], r["steps_strict"], r["steps"], r["verb_calls"],
                    r["tokens"].get("input", ""), r["tokens_cached"], r["tokens"].get("output", ""), r["cost_usd"],
                    r["seconds"], r["final_action"], r["fail_returned"], r["api_error"], r["activation_failure"],
                    r["trice_commit"]]
            w.writerow(["" if v is None else str(v).lower() if isinstance(v, bool) else v for v in vals])

    # totals, computed from the rows that went into the CSV
    def block(sel):
        rs = [r for r in rows if sel(r)]
        k = len(rs)
        sc = sum(r["score"] for r in rs)
        sc_strict = sum(r["score_strict"] for r in rs)
        official = [r["steps_official"] for r in rs if r["steps_official"] is not None]
        strict = [r["steps_strict"] for r in rs if r["steps_strict"] is not None]
        return {"tasks": k, "score": round(sc, 3), "rate": round(sc / k, 4) if k else None,
                "score_strict": round(sc_strict, 3), "rate_strict": round(sc_strict / k, 4) if k else None,
                "tasks_with_result": sum(1 for r in rs if r["category"] != "not run"),
                "api_errors": sum(1 for r in rs if r["api_error"]),
                "over_step_limit": sum(1 for r in rs if r["category"] == "over step limit"),
                "over_strict_step_limit": sum(1 for r in rs if (r["steps_strict"] or 0) > limit),
                "mean_steps_official": round(sum(official) / len(official), 2) if official else None,
                "mean_steps_strict": round(sum(strict) / len(strict), 2) if strict else None,
                "tokens_in": sum(r["tokens"].get("input", 0) for r in rs),
                "tokens_cached": sum(r["tokens_cached"] for r in rs),
                "tokens_out": sum(r["tokens"].get("output", 0) for r in rs),
                "cost_usd": round(sum(r["cost_usd"] for r in rs), 2)}
    totals = {"all": block(lambda r: True),
              "unseen (outside the development set)": block(lambda r: not r["dev_set"]),
              "development set": block(lambda r: r["dev_set"]),
              "feasible": block(lambda r: r["feasible"] is True),
              "infeasible": block(lambda r: r["feasible"] is False)}
    res = {
        "benchmark": "WindowsAgentArena (original, microsoft/WindowsAgentArena)",
        "commit": os.environ.get("COMMIT"),
        "model": os.environ.get("MODEL"),
        "date": datetime.date.today().isoformat(),
        "step_limit": limit,
        "step_count": "official: one model turn is one step (WAA lib_run_single.py: one agent.predict() call); "
                      "strict: every verb call and every step a batch ran",
        "selection": os.environ.get("SELECTION"),
        "dry_run_without_trice": os.environ.get("DRY") == "true",
        "tasks_selected": n,
        "tasks_with_result": sum(1 for r in rows if r["category"] != "not run"),
        "score_sum": total,
        "success_rate": round(total / n, 4) if n else 0.0,
        "score_sum_strict": total_strict,
        "success_rate_strict": round(total_strict / n, 4) if n else 0.0,
        "per_domain": {d: {"tasks": c, "score": round(sc, 3), "rate": round(sc / c, 4),
                           "score_strict": round(ss, 3), "rate_strict": round(ss / c, 4)}
                       for d, (c, sc, ss) in per_domain.items()},
        "tokens": {"input": tok_in, "output": tok_out},
        "cost_usd_estimate": cost,
        "prices_usd_per_million": {"input": pin, "output": pout, "cached_input": pcache},
        "totals": totals,
        "tasks": rows,
    }
    json.dump(res, open(os.path.join(out, "results.json"), "w", encoding="utf-8"), indent=2, ensure_ascii=False)
    md = [
        f"# Trice on WindowsAgentArena: {res['success_rate']*100:.1f}% ({total:g} of {n})",
        "",
        f"Commit `{res['commit']}`, model `{res['model']}`, {res['date']}, step limit {res['step_limit']}, selection `{res['selection']}`"
        + (", **dry run: Trice was not started**" if res["dry_run_without_trice"] else "") + ".",
        f"{res['tasks_with_result']} of {n} tasks produced a result; the rest count as failures.",
        "One run per task, no retries. Scored by WAA's own evaluators.",
        f"Steps are counted as WAA counts them: one model turn is one step. Under the strict count (every verb call "
        f"and every step a batch ran) the rate is {res['success_rate_strict']*100:.1f}% ({total_strict:g} of {n}).",
        "",
        "| Domain | Tasks | Score | Rate | Rate (strict) |", "| --- | ---: | ---: | ---: | ---: |",
    ]
    for d, v in res["per_domain"].items():
        md.append(f"| {d} | {v['tasks']} | {v['score']:g} | {v['rate']*100:.0f}% | {v['rate_strict']*100:.0f}% |")
    md += ["", "| Group | Tasks | Score | Rate | Rate (strict) | Cost USD (estimate) |", "| --- | ---: | ---: | ---: | ---: | ---: |"]
    for name, b in totals.items():
        rate = "" if b["rate"] is None else f"{b['rate']*100:.1f}%"
        rate_strict = "" if b["rate_strict"] is None else f"{b['rate_strict']*100:.1f}%"
        md.append(f"| {name} | {b['tasks']} | {b['score']:g} | {rate} | {rate_strict} | {b['cost_usd']} |")
    md += ["", f"Tokens: {tok_in:,} read, {tok_out:,} written, about ${cost}", "",
           "| Task | Result | Cause | Time | Turns | Strict steps | Tokens in/out |",
           "| --- | --- | --- | ---: | ---: | ---: | ---: |"]
    for r in rows:
        mark = "pass" if r["score"] >= 1 - 1e-9 else r["category"]
        if mark == "pass" and r["score_strict"] < 1 - 1e-9:
            mark = "pass (over the strict count)"
        t = r["tokens"]
        official = "" if r["steps_official"] is None else r["steps_official"]
        strict = "" if r["steps_strict"] is None else r["steps_strict"]
        md.append(f"| {r['domain']}/{r['id'][:13]} {r['instruction'][:70].replace('|', '/')} | {mark} | {str(r['cause'])[:160].replace('|', '/')} | "
                  f"{r['seconds'] or ''} | {official} | {strict} | {t.get('input','')}/{t.get('output','')} |")
    open(os.path.join(out, "results.md"), "w", encoding="utf-8").write("\n".join(md) + "\n")
    print("\n".join(md))


if __name__ == "__main__":
    main()
