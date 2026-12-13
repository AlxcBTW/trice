#!/usr/bin/env python3
"""Merges the per-task summaries of all shards into results.json and results.md.

usage: summarize.py <shards dir> <selected tasks json> <out dir>
  env: COMMIT, MODEL, STEP_LIMIT, SELECTION, DRY, PRICE_IN, PRICE_OUT (USD per million tokens, optional)

Every selected task counts. One that crashed, never started or has no result
is a failure with its reason, not a dropped row.
"""
import collections
import datetime
import glob
import json
import os
import sys


def category(s):
    if s is None:
        return "not run", "no result: the task crashed or never started"
    if s.get("harness_error"):
        return "harness error", s["harness_error"]
    if s.get("step_limit_exceeded"):
        return "over step limit", f"{s.get('steps')} steps"
    if s.get("score", 0) >= 1.0 - 1e-9:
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
    selected = json.load(open(selected_file, encoding="utf-8"))
    found = {}
    for path in glob.glob(os.path.join(shards, "**", "summary.json"), recursive=True):
        s = json.load(open(path, encoding="utf-8"))
        found[(s["domain"], s["id"])] = s
    pin, pout = os.environ.get("PRICE_IN"), os.environ.get("PRICE_OUT")
    rows, per_domain = [], collections.defaultdict(lambda: [0, 0.0])
    tok_in = tok_out = 0
    for domain, ids in selected.items():
        for tid in ids:
            s = found.get((domain, tid))
            cat, why = category(s)
            score = float(s.get("score", 0)) if s else 0.0
            tk = (s or {}).get("tokens") or {}
            tok_in += tk.get("input", 0)
            tok_out += tk.get("output", 0)
            per_domain[domain][0] += 1
            per_domain[domain][1] += score
            rows.append({
                "domain": domain, "id": tid, "instruction": (s or {}).get("instruction", ""),
                "score": score, "category": cat, "cause": why,
                "seconds": (s or {}).get("seconds"), "agent_seconds": (s or {}).get("agent_seconds"),
                "steps": (s or {}).get("steps"), "tokens": tk,
                "state_score_if_done": (s or {}).get("state_score_if_done"),
                "consents_asked": (s or {}).get("consents_asked"), "activation_failure": (s or {}).get("activation_failure"),
            })
    n = len(rows)
    total = sum(r["score"] for r in rows)
    cost = None
    if pin and pout:
        cost = round(tok_in / 1e6 * float(pin) + tok_out / 1e6 * float(pout), 2)
    res = {
        "benchmark": "WindowsAgentArena (original, microsoft/WindowsAgentArena)",
        "commit": os.environ.get("COMMIT"),
        "model": os.environ.get("MODEL"),
        "date": datetime.date.today().isoformat(),
        "step_limit": int(os.environ.get("STEP_LIMIT", "50")),
        "selection": os.environ.get("SELECTION"),
        "dry_run_without_trice": os.environ.get("DRY") == "true",
        "tasks_selected": n,
        "tasks_with_result": sum(1 for r in rows if r["category"] != "not run"),
        "score_sum": total,
        "success_rate": round(total / n, 4) if n else 0.0,
        "per_domain": {d: {"tasks": c, "score": round(sc, 3), "rate": round(sc / c, 4)} for d, (c, sc) in per_domain.items()},
        "tokens": {"input": tok_in, "output": tok_out},
        "cost_usd_estimate": cost,
        "tasks": rows,
    }
    os.makedirs(out, exist_ok=True)
    json.dump(res, open(os.path.join(out, "results.json"), "w", encoding="utf-8"), indent=2, ensure_ascii=False)
    md = [
        f"# Trice on WindowsAgentArena: {res['success_rate']*100:.1f}% ({total:g} of {n})",
        "",
        f"Commit `{res['commit']}`, model `{res['model']}`, {res['date']}, step limit {res['step_limit']}, selection `{res['selection']}`"
        + (", **dry run: Trice was not started**" if res["dry_run_without_trice"] else "") + ".",
        f"{res['tasks_with_result']} of {n} tasks produced a result; the rest count as failures.",
        "One run per task, no retries. Scored by WAA's own evaluators.",
        "",
        "| Domain | Tasks | Score | Rate |", "| --- | ---: | ---: | ---: |",
    ]
    for d, v in res["per_domain"].items():
        md.append(f"| {d} | {v['tasks']} | {v['score']:g} | {v['rate']*100:.0f}% |")
    md += ["", f"Tokens: {tok_in:,} read, {tok_out:,} written" + (f", about ${cost}" if cost is not None else ""), "",
           "| Task | Result | Cause | Time | Steps | Tokens in/out |", "| --- | --- | --- | ---: | ---: | ---: |"]
    for r in rows:
        mark = "pass" if r["score"] >= 1 - 1e-9 else r["category"]
        t = r["tokens"]
        md.append(f"| {r['domain']}/{r['id'][:13]} {r['instruction'][:70].replace('|', '/')} | {mark} | {str(r['cause'])[:160].replace('|', '/')} | "
                  f"{r['seconds'] or ''} | {r['steps'] if r['steps'] is not None else ''} | {t.get('input','')}/{t.get('output','')} |")
    open(os.path.join(out, "results.md"), "w", encoding="utf-8").write("\n".join(md) + "\n")
    print("\n".join(md))


if __name__ == "__main__":
    main()
