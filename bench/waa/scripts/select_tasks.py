#!/usr/bin/env python3
"""Picks WAA tasks and splits them into shards.

usage: select_tasks.py <WAA client dir> <selection> <shards>

selection is one of:
  all             the 154 tasks of test_all.json
  small           WAA's own test_small.json
  smoke           three cheap tasks (Notepad, two Settings) to prove the pipeline
  spread:N        N tasks spread evenly over the domains, the same ones every time
  a domain name   for example notepad, settings, libreoffice_calc
  a list          domain names and task ids separated by commas

Prints one JSON object for a GitHub matrix: {"include": [{"shard": 0, "count": n, "tasks": "<json>"}]}
"""
import json
import os
import sys

SMOKE = {
    "notepad": ["366de66e-cbae-4d72-b042-26390db2b145-WOS"],
    "settings": ["9504989a-0d6e-4017-aefb-d359f6c752aa-wos", "37e10fc4-b4c5-4b02-a65c-bfae8bc51d3f-wos"],
}


def main() -> None:
    client, selection, shards = sys.argv[1], sys.argv[2].strip(), int(sys.argv[3])
    base = os.path.join(client, "evaluation_examples_windows")
    load = lambda name: json.load(open(os.path.join(base, name), encoding="utf-8"))
    everything = load("test_all.json")

    if selection == "all":
        picked = everything
    elif selection == "small":
        picked = load("test_small.json")
    elif selection == "smoke":
        picked = SMOKE
    elif selection.startswith("spread:"):
        want = int(selection.split(":", 1)[1])
        picked = {d: [] for d in everything}
        queues = {d: sorted(ids) for d, ids in everything.items()}
        left = want
        while left > 0 and any(queues.values()):
            for d in everything:
                if left > 0 and queues[d]:
                    picked[d].append(queues[d].pop(0))
                    left -= 1
    else:
        picked = {}
        for item in (i.strip() for i in selection.split(",") if i.strip()):
            if item in everything:
                picked.setdefault(item, []).extend(everything[item])
            else:
                hits = [(d, i) for d, ids in everything.items() for i in ids if i == item]
                if not hits:
                    sys.exit(f"unknown task or domain: {item}")
                picked.setdefault(hits[0][0], []).append(item)
    flat = [(d, i) for d, ids in picked.items() for i in ids]
    if not flat:
        sys.exit("no tasks selected")
    shards = max(1, min(shards, len(flat)))
    out = []
    for s in range(shards):
        mine = {}
        for n, (d, i) in enumerate(flat):
            if n % shards == s:
                mine.setdefault(d, []).append(i)
        out.append({"shard": s, "count": sum(len(v) for v in mine.values()), "tasks": json.dumps(mine, separators=(",", ":"))})
    print(json.dumps({"include": out}, separators=(",", ":")))


if __name__ == "__main__":
    main()
