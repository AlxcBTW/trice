#!/usr/bin/env bash
# Runs WAA tasks with Trice on this PC (Docker Desktop, WSL2 backend, KVM loaded by kvm.sh).
# usage: run-local.sh <selection> <name> [model] [max_minutes]
#   selection: as bench/waa/scripts/select_tasks.py (smoke, spread:N, small, a domain, ids)
#
# Every task starts from the golden image: a fresh copy-on-write overlay (qcow2, backing file =
# the golden raw disk, mounted read-only), a freshly booted VM, deleted after the task. The golden
# disk is never written. Only small files beside data.img are copied, so the disk cost per task is
# the overlay's writes (a few GB at most) and it is freed right after.
# Needs: image winarena-slim, trice.zip at $TRICE_ZIP built from TRICE_COMMIT (recorded as trice_commit in every summary.json), results go to $OUT/<name>.
# The API key is read from the user's Windows environment into a variable and handed to
# `docker exec` by name; it is never printed, written or put on a command line.
set -uo pipefail
export MSYS_NO_PATHCONV=1
SEL="$1"; NAME="$2"; MODEL="${3:-claude-opus-5-5}"; MAXMIN="${4:-10}"
HERE="$(cd "$(dirname "$0")/.." && pwd -W)"
TRICE_ZIP="${TRICE_ZIP:?path to trice.zip}"
OUT="${OUT:?results folder}/$NAME"; mkdir -p "$OUT/results"; OUT="$(cygpath -m "$OUT")"   # C:/... form: node and docker cp need it
RAM="${RAM:-8G}"; CORES="${CORES:-8}"; MIN_FREE_GB="${MIN_FREE_GB:-22}"
# Hard stop on estimated spend: before each task the cost of the finished tasks is added up from their
# summary.json (claude-opus-5-5: $4 in, $0.20 cached, $20 out per million tokens) and the loop stops at
# MAX_SPEND_USD. 0 means no limit.
MAX_SPEND_USD="${MAX_SPEND_USD:-0}"
spent_usd() {
  node -e '
const fs=require("fs"),path=require("path");let usd=0;
(function walk(d){for(const e of fs.readdirSync(d,{withFileTypes:true})){const p=path.join(d,e.name);
  if(e.isDirectory())walk(p);else if(e.name==="summary.json"){try{const k=(JSON.parse(fs.readFileSync(p,"utf8")).tokens)||{};
  const i=k.input||0,c=k.cached||0,o=k.output||0;usd+=(Math.max(i-c,0)*4+c*0.2+o*20)/1e6}catch(_){}}}})(process.argv[1]);
console.log(usd.toFixed(2))' "$OUT/results"
}

ANTHROPIC_API_KEY="$(powershell -NoProfile -Command "[Environment]::GetEnvironmentVariable('ANTHROPIC_API_KEY','User')" | tr -d '\r\n')"
[ -n "$ANTHROPIC_API_KEY" ] || { echo "ANTHROPIC_API_KEY is not set for the user"; exit 2; }
export ANTHROPIC_API_KEY

# the task list: "domain id" per line, from the same selector the CI uses
docker run --rm --entrypoint /bin/bash -v "$HERE/scripts/select_tasks.py":/tmp/select_tasks.py:ro winarena-slim -c \
  "python /tmp/select_tasks.py /client '$SEL' 1" > "$OUT/selection.json"
node -e '
const m=JSON.parse(require("fs").readFileSync(process.argv[1],"utf8"));
const t=JSON.parse(m.include[0].tasks);
for(const [d,ids] of Object.entries(t)) for(const i of ids) console.log(d+" "+i);' "$OUT/selection.json" > "$OUT/tasks.txt"
echo "$(wc -l < "$OUT/tasks.txt") tasks"

run_one() {  # domain id index
  local dom="$1" id="$2" n="$3" vol="waa-vm-$NAME" ct="waa-$NAME"
  local free; free=$(df -Pk /c | awk 'NR==2{print int($4/1048576)}')
  if [ "$free" -lt "$MIN_FREE_GB" ]; then echo "only $free GB free on C:, stopping"; return 3; fi
  docker rm -f "$ct" >/dev/null 2>&1; docker volume rm -f "$vol" >/dev/null 2>&1
  docker volume create "$vol" >/dev/null
  docker run --rm -v waa-storage:/gold:ro -v "$vol":/to --entrypoint /bin/bash winarena-slim -c '
    set -e
    for f in /gold/*; do case "$f" in */data.img) ;; *) cp -a "$f" /to/ ;; esac; done
    qemu-img create -f qcow2 -F raw -b /gold/data.img /to/data.qcow2 >/dev/null' || return 4
  docker run -d --name "$ct" --device /dev/kvm --device /dev/net/tun --cap-add NET_ADMIN --stop-timeout 120 \
    -e RAM_SIZE="$RAM" -e CPU_CORES="$CORES" -e HV=N -e DISK_FMT=qcow2 -v waa-storage:/gold:ro -v "$vol":/storage \
    --entrypoint /bin/bash winarena-slim -c './entry.sh --prepare-image false --start-client false' >/dev/null || return 4
  local up=0
  for i in $(seq 1 90); do
    docker logs "$ct" 2>&1 | grep -q 'server ready' && { up=1; break; }
    sleep 10
  done
  if [ "$up" != 1 ]; then docker logs --tail 30 "$ct" > "$OUT/results/boot-failed-$n.log" 2>&1; return 5; fi
  docker cp "$HERE/agent/agent.py" "$ct":/client/mm_agents/trice/agent.py
  docker cp "$HERE/vm/run-trice.ps1" "$ct":/client/mm_agents/trice/run-trice.ps1
  docker cp "$HERE/agent/run_trice.py" "$ct":/client/run_trice.py
  docker cp "$TRICE_ZIP" "$ct":/client/trice.zip
  docker exec "$ct" sh -c "echo '{\"$dom\": [\"$id\"]}' > /client/tasks.json; rm -rf /client/results; mkdir -p /client/results"
  docker exec -e ANTHROPIC_API_KEY -e TRICE_COMMIT="${TRICE_COMMIT:-unknown}" -w /client "$ct" python run_trice.py --tasks tasks.json --result_dir results \
    --trice_zip trice.zip --model "$MODEL" --cap_seconds $((MAXMIN * 60)) > "$OUT/client-$n.log" 2>&1
  docker cp "$ct":/client/results/. "$OUT/results/" >/dev/null 2>&1
  docker logs "$ct" > "$OUT/container-$n.log" 2>&1
}

n=0
while read -r dom id; do
  n=$((n + 1))
  # resumable: a task that already has a result in this run is not run (and not paid for) again
  if [ -f "$OUT/results/$dom/$id/summary.json" ]; then echo "[$n] $dom $id: already has a result, skipped"; continue; fi
  if [ "$MAX_SPEND_USD" != 0 ]; then
    spent=$(spent_usd)
    if node -e 'process.exit(Number(process.argv[1])>=Number(process.argv[2])?0:1)' "$spent" "$MAX_SPEND_USD"; then
      echo "estimated spend \$$spent reached the limit of \$$MAX_SPEND_USD, stopping before task $n"; break
    fi
  fi
  echo "[$n] $dom $id"
  run_one "$dom" "$id" "$n"; rc=$?
  docker stop -t 60 "waa-$NAME" >/dev/null 2>&1; docker rm -f "waa-$NAME" >/dev/null 2>&1
  docker volume rm -f "waa-vm-$NAME" >/dev/null 2>&1
  [ $rc = 3 ] && break
done < "$OUT/tasks.txt"
echo "done: $OUT"
