// Usage: node make-results.mjs path/to/tasks.csv
// Writes results-table.tex next to this file and prints the macro block for main.tex.
// tasks.csv comes from bench/waa/scripts/summarize.py (branch waa).
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const text = readFileSync(process.argv[2], "utf8").trim().split(/\r?\n/);
const cols = text[0].split(",");
const rows = text.slice(1).map((l) => {
  const v = l.split(",");
  return Object.fromEntries(cols.map((c, i) => [c, v[i]]));
});
const num = (x) => (x === "" || x === undefined || x === "None" ? 0 : Number(x));
const yes = (x) => x === "True" || x === "true" || x === "1";
const pct = (a, n) => (n ? `${((100 * a) / n).toFixed(1)}\\%` : "n/a");
const sum = (xs) => xs.reduce((a, b) => a + b, 0);
const median = (xs) => {
  const s = [...xs].sort((a, b) => a - b);
  const m = s.length >> 1;
  return s.length ? (s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2) : 0;
};
const fmt = (x, d = 1) => (Number.isInteger(x) ? String(x) : x.toFixed(d));

// per-app table
const apps = [...new Set(rows.map((r) => r.app))].sort();
const esc = (s) => s.replace(/_/g, "\\_");
let t = "\\begin{tabular}{@{}lrrrrrr@{}}\n\\toprule\nApp & Tasks & Dev & Score & Rate & Rate (strict) & Rate outside dev \\\\\n\\midrule\n";
for (const a of apps) {
  const r = rows.filter((x) => x.app === a);
  const u = r.filter((x) => !yes(x.dev_set));
  t += `\\texttt{${esc(a)}} & ${r.length} & ${r.length - u.length} & ${fmt(sum(r.map((x) => num(x.score))), 2)} & ${pct(sum(r.map((x) => num(x.score))), r.length)} & ${pct(sum(r.map((x) => num(x.score_strict))), r.length)} & ${u.length ? pct(sum(u.map((x) => num(x.score))), u.length) : "n/a"} \\\\\n`;
}
const uAll = rows.filter((x) => !yes(x.dev_set));
t += `\\midrule\nAll & ${rows.length} & ${rows.length - uAll.length} & ${fmt(sum(rows.map((x) => num(x.score))), 2)} & ${pct(sum(rows.map((x) => num(x.score))), rows.length)} & ${pct(sum(rows.map((x) => num(x.score_strict))), rows.length)} & ${pct(sum(uAll.map((x) => num(x.score))), uAll.length)} \\\\\n\\bottomrule\n\\end{tabular}\n`;
writeFileSync(join(here, "results-table.tex"), t);

// macro block
const sc = (r) => sum(r.map((x) => num(x.score)));
const scStrict = (r) => sum(r.map((x) => num(x.score_strict)));
const out = [];
const def = (n, v) => out.push(`\\renewcommand{\\${n}}{${v}}`);
const sel = (f) => rows.filter(f);
for (const [k, r] of [["All", rows], ["Unseen", uAll], ["Dev", sel((x) => yes(x.dev_set))], ["Feas", sel((x) => yes(x.feasible))], ["Inf", sel((x) => x.feasible === "False")]]) {
  def(`res${k}Score`, fmt(sc(r), 2));
  def(`res${k}Rate`, pct(sc(r), r.length));
  def(`res${k}ScoreStrict`, fmt(scStrict(r), 2));
  def(`res${k}RateStrict`, pct(scStrict(r), r.length));
}
// Steps over the cap of 50. Official = model turns (never above 50 by construction); strict = every verb call
// and every step a do-steps batch ran. "Solved" = the evaluator accepted the final state, which shows as a
// score above 0 under the official count (the strict score of such a task is 0).
const CAP = 50;
const known = (c) => rows.filter((x) => x[c] !== "" && x[c] !== undefined && x[c] !== "None");
const overStrict = rows.filter((x) => x.steps_strict !== "" && num(x.steps_strict) > CAP);
def("resOverCap", String(known("steps_official").filter((x) => num(x.steps_official) > CAP).length));
def("resOverStrict", String(overStrict.length));
def("resOverStrictSolved", String(overStrict.filter((x) => num(x.score) > 0).length));
def("resApiErrors", String(sel((x) => yes(x.api_error)).length));
def("resActFail", String(sel((x) => yes(x.activation_failure)).length));
for (const [k, c, d] of [["Turns", "steps_official", 1], ["StrictSteps", "steps_strict", 1], ["Calls", "verb_calls", 1], ["TokIn", "tokens_in", 0], ["TokCached", "tokens_cached", 0], ["TokOut", "tokens_out", 0], ["Cost", "cost_usd", 2], ["Sec", "seconds", 0]]) {
  const xs = (c.startsWith("steps_") ? known(c) : rows).map((x) => num(x[c]));
  def(`res${k}Mean`, fmt(sum(xs) / (xs.length || 1), d));
  def(`res${k}Median`, fmt(median(xs), d));
  def(`res${k}Total`, fmt(sum(xs), d));
}
console.log("% Paste over the matching \\newcommand lines. Still by hand: resDate, resHarnessCommit, resRank, resRun, resNotRun, resTimedOut.");
console.log("% (Use \\renewcommand after the block, or replace the \\newcommand lines.)");
console.log(out.join("\n"));
