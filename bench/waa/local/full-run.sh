#!/usr/bin/env bash
# The full WAA run (154 tasks) on this PC, in one command.
#
#   bash bench/waa/local/full-run.sh             preflight only: checks, build, zip; nothing paid
#   bash bench/waa/local/full-run.sh --go        preflight, then the run (needs the user's yes)
#   bash bench/waa/local/full-run.sh --record-golden   store the golden image's stamp (once, after
#                                                       the image was last changed on purpose)
#   [commit]  optional last argument: the main commit to run; default is origin/main
#
# Preflight, all of it must pass before any paid task:
#   1. CI of that main commit is green
#   2. Trice is built at exactly that commit (the Rust sources of this branch equal the commit's)
#   3. C: has at least 22 GB free (28 GB to build)
#   4. KVM is loaded (kvm.sh)
#   5. the golden image is untouched (size and mtime of data.img equal the recorded stamp) and
#      no WAA container is running
#   6. the API key is present (checked by name; its value is never printed)
# The run: all 154 tasks in test_all.json order, each on a fresh overlay, resumable (run the same
# command again to continue), results in bench/waa/results/full-<commit>/, hard stop at an
# estimated $60 (MAX_SPEND_USD). At the end summarize.py writes results.json, results.md, tasks.csv.
set -uo pipefail
export MSYS_NO_PATHCONV=1
cd "$(dirname "$0")/../../.."          # repo (worktree) root
ROOT="$(pwd)"; ROOTW="$(pwd -W)"
GO=0; RECORD=0; COMMIT_ARG=""
for a in "$@"; do case "$a" in --go) GO=1 ;; --record-golden) RECORD=1 ;; *) COMMIT_ARG="$a" ;; esac; done
WORK="${WAA_WORK:-$HOME/.trice-waa}"; mkdir -p "$WORK"
REPO="${REPO:-AlxcBTW/trice}"
MAX_SPEND_USD="${MAX_SPEND_USD:-60}"
fail() { echo "PREFLIGHT FAILED: $*"; exit 1; }
free_gb() { df -Pk /c | awk 'NR==2{print int($4/1048576)}'; }
stamp() { docker run --rm -v waa-storage:/g:ro --entrypoint stat winarena-slim -c '%s %Y' /g/data.img; }

if [ "$RECORD" = 1 ]; then stamp > "$WORK/golden.stamp"; echo "golden stamp recorded: $(cat "$WORK/golden.stamp")"; exit 0; fi

git fetch -q origin || fail "git fetch"
FULL="$(git rev-parse "${COMMIT_ARG:-origin/main}")" || fail "unknown commit"
COMMIT="$(git rev-parse --short=7 "$FULL")"
echo "main commit: $COMMIT"

# 1. CI
runs="$(gh run list --repo "$REPO" --commit "$FULL" --json name,status,conclusion -q '.[] | .name+" "+.status+" "+.conclusion')"
[ -n "$runs" ] || fail "no CI run found for $COMMIT"
echo "$runs" | grep -qv 'completed success' && fail "CI of $COMMIT is not green: $runs"
echo "1 ok: CI of $COMMIT is green"

# 3 (before the build). disk
[ "$(free_gb)" -ge 28 ] || fail "C: has $(free_gb) GB free, the build needs 28"

# 2. Trice at exactly that commit: bring main's sources into this branch, then compare them
if ! git diff --quiet "$FULL" HEAD -- crates Cargo.toml Cargo.lock; then
  git diff --quiet || fail "uncommitted changes in this worktree; commit them first"
  git merge -q --no-edit "$FULL" -m "Merge main ($COMMIT) into waa" || fail "merge of $COMMIT failed"
fi
git diff --quiet "$FULL" HEAD -- crates Cargo.toml Cargo.lock || fail "Rust sources differ from $COMMIT after the merge"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$WORK/target-waa}" CARGO_INCREMENTAL=0
cargo build --release -p trice 2>&1 | tail -2
[ -f "$CARGO_TARGET_DIR/release/trice.exe" ] || fail "no trice.exe after the build"
STAGE="$WORK/pkg-$COMMIT"; rm -rf "$STAGE"; mkdir -p "$STAGE"
cp "$CARGO_TARGET_DIR/release/trice.exe" "$CARGO_TARGET_DIR/release/DirectML.dll" "$STAGE/"
for d in msvcp140.dll msvcp140_1.dll vcruntime140.dll vcruntime140_1.dll; do cp "/c/Windows/System32/$d" "$STAGE/" || fail "$d missing"; done
ZIP="$WORK/trice-$COMMIT.zip"; rm -f "$ZIP"
powershell -NoProfile -Command "Compress-Archive -Path '$(cygpath -w "$STAGE")\\*' -DestinationPath '$(cygpath -w "$ZIP")' -Force" || fail "zip"
echo "2 ok: trice built at $COMMIT, $(du -h "$ZIP" | cut -f1) zip"

# 3. disk
[ "$(free_gb)" -ge 22 ] || fail "C: has $(free_gb) GB free, the run needs 22"
echo "3 ok: $(free_gb) GB free on C:"

# 4. KVM
bash "$ROOT/bench/waa/local/kvm.sh" >/dev/null 2>&1 || fail "KVM could not be loaded"
echo "4 ok: KVM loaded"

# 5. golden image untouched, nothing else running
docker image inspect winarena-slim >/dev/null 2>&1 || fail "docker image winarena-slim is missing"
[ -f "$WORK/golden.stamp" ] || fail "no golden stamp; after checking the image run: full-run.sh --record-golden"
[ "$(stamp)" = "$(cat "$WORK/golden.stamp")" ] || fail "golden image data.img changed since the stamp was recorded"
[ -z "$(docker ps --format '{{.Names}}' | grep '^waa-')" ] || fail "a WAA container is running: $(docker ps --format '{{.Names}}' | grep '^waa-' | tr '\n' ' ')"
echo "5 ok: golden image unchanged, no WAA container running"

# 6. key
k="$(powershell -NoProfile -Command "[Environment]::GetEnvironmentVariable('ANTHROPIC_API_KEY','User')" | tr -d '\r\n')"
[ -n "$k" ] || fail "ANTHROPIC_API_KEY is not set for the user"; unset k
echo "6 ok: ANTHROPIC_API_KEY is set (value not shown)"

NAME="full-$COMMIT"; OUT="$ROOT/bench/waa/results"
if [ "$GO" != 1 ]; then
  echo "Preflight passed. Nothing was started. To run all 154 tasks:  bash bench/waa/local/full-run.sh --go $COMMIT"
  exit 0
fi

echo "starting: all 154 tasks, commit $COMMIT, hard stop at \$$MAX_SPEND_USD estimated, results in bench/waa/results/$NAME"
TRICE_COMMIT="$COMMIT" TRICE_ZIP="$ZIP" OUT="$OUT" MAX_SPEND_USD="$MAX_SPEND_USD" \
  bash "$ROOT/bench/waa/local/run-local.sh" all "$NAME" claude-opus-5-5 10 2>&1 | grep -v 'sk-ant'
RES="$OUT/$NAME"

# summary: python runs in the docker image (the host has none)
docker run --rm -e COMMIT="$COMMIT" -e MODEL=claude-opus-5-5 -e SELECTION=all -e STEP_LIMIT=50 \
  -e WAA_EXAMPLES=/client/evaluation_examples_windows/examples \
  -v "$ROOTW/bench/waa":/w:ro -v "$RES":/res --entrypoint python winarena-slim \
  /w/scripts/summarize.py /res/results /res/tasks.txt /res/summary | tail -25
bash "$ROOT/bench/waa/scripts/check-secrets.sh" "$RES/summary" "$RES/results" 2>&1 | tail -3
echo "finished. Results: bench/waa/results/$NAME/summary (results.json, results.md, tasks.csv)"
