#!/usr/bin/env bash
# Runs WAA tasks with Trice on this PC (Docker Desktop, WSL2 backend, KVM loaded by kvm.sh).
# usage: run-local.sh <selection> <vm-name> [model] [max_minutes]
#   selection: as bench/waa/scripts/select_tasks.py (smoke, spread:N, small, a domain, ids)
# The golden image is the Docker volume waa-storage; each VM gets its own copy, volume waa-vm-<name>.
# Needs: image winarena-slim, trice.zip at $TRICE_ZIP, results go to $OUT/<name>.
# The API key is read from the user's Windows environment into a variable and handed to
# `docker exec` by name; it is never printed, written or put on a command line.
set -euo pipefail
export MSYS_NO_PATHCONV=1
SEL="$1"; NAME="$2"; MODEL="${3:-claude-opus-5-5}"; MAXMIN="${4:-10}"
HERE="$(cd "$(dirname "$0")/.." && pwd)"
TRICE_ZIP="${TRICE_ZIP:?path to trice.zip}"
OUT="${OUT:?results folder}/$NAME"; mkdir -p "$OUT"
RAM="${RAM:-8G}"; CORES="${CORES:-8}"
VOL="waa-vm-$NAME"; CT="waa-$NAME"

ANTHROPIC_API_KEY="$(powershell -NoProfile -Command "[Environment]::GetEnvironmentVariable('ANTHROPIC_API_KEY','User')" | tr -d '\r\n')"
[ -n "$ANTHROPIC_API_KEY" ] || { echo "ANTHROPIC_API_KEY is not set for the user"; exit 2; }
export ANTHROPIC_API_KEY

# Each VM is a copy-on-write overlay (qcow2) over the golden raw disk, mounted read-only at
# /gold. Only the small files beside data.img are copied. Never copy the whole image: the disk
# has to stay above 20 GB free.
FREE_GB=$(df -Pk /c | awk 'NR==2{print int($4/1048576)}')
echo "free on C: ${FREE_GB:-?} GB"
[ "${FREE_GB:-99}" -ge 22 ] || { echo "less than 22 GB free, not starting"; exit 3; }
if ! docker volume inspect "$VOL" >/dev/null 2>&1; then
  docker volume create "$VOL" >/dev/null
  docker run --rm -v waa-storage:/gold:ro -v "$VOL":/to --entrypoint /bin/bash winarena-slim -c '
    set -e
    for f in /gold/*; do case "$f" in */data.img) ;; *) cp -a "$f" /to/ ;; esac; done
    qemu-img create -f qcow2 -F raw -b /gold/data.img /to/data.qcow2 >/dev/null'
fi
docker rm -f "$CT" >/dev/null 2>&1 || true
docker run -d --name "$CT" --device /dev/kvm --device /dev/net/tun --cap-add NET_ADMIN --stop-timeout 120 \
  -e RAM_SIZE="$RAM" -e CPU_CORES="$CORES" -e HV=N -e DISK_FMT=qcow2 -v waa-storage:/gold:ro -v "$VOL":/storage \
  --entrypoint /bin/bash winarena-slim -c './entry.sh --prepare-image false --start-client false' >/dev/null
for i in $(seq 1 120); do
  docker logs "$CT" 2>&1 | grep -q 'VM started, server ready' && break
  sleep 10
done
docker logs "$CT" 2>&1 | grep -q 'VM started, server ready' || { docker logs --tail 40 "$CT"; echo "VM did not come up"; exit 1; }

docker cp "$HERE/agent/agent.py" "$CT":/client/mm_agents/trice/agent.py
docker cp "$HERE/vm/run-trice.ps1" "$CT":/client/mm_agents/trice/run-trice.ps1
docker cp "$HERE/agent/run_trice.py" "$CT":/client/run_trice.py
docker cp "$HERE/scripts/select_tasks.py" "$CT":/tmp/select_tasks.py
docker cp "$TRICE_ZIP" "$CT":/client/trice.zip
docker exec "$CT" sh -c "python /tmp/select_tasks.py /client '$SEL' 1 | python -c 'import json,sys; print(json.load(sys.stdin)[\"include\"][0][\"tasks\"])' > /client/tasks.json"
docker exec "$CT" sh -c 'rm -rf /client/results; mkdir -p /client/results'
set +e
docker exec -e ANTHROPIC_API_KEY -w /client "$CT" python run_trice.py --tasks tasks.json --result_dir results \
  --trice_zip trice.zip --model "$MODEL" --cap_seconds $((MAXMIN * 60)) > "$OUT/client.log" 2>&1
set -e
docker cp "$CT":/client/results/. "$OUT/results"
docker logs "$CT" > "$OUT/container.log" 2>&1 || true
docker cp "$CT":/client/tasks.json "$OUT/tasks.json"
docker stop -t 120 "$CT" >/dev/null || true
echo "done: $OUT"
