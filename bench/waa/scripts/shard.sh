#!/usr/bin/env bash
# Runs one shard of WindowsAgentArena on a Linux host with /dev/kvm.
# usage: shard.sh <step>   steps: disk | image | prepare | run
# Environment: WAA (checkout of microsoft/WindowsAgentArena), OVERLAY (bench/waa),
# WORK (scratch dir), plus for `run`: TASKS_FILE, MODEL, CAP_SECONDS, DRY, TRICE_ZIP.
# The API key is only ever in the environment, never on a command line.
set -euo pipefail
CLIENT="$WAA/src/win-arena-container/client"
SETUP="$WAA/src/win-arena-container/vm/setup"
STORAGE="$WORK/storage"
IMAGE=windowsarena/winarena-dev:latest
RAM="${RAM_SIZE:-8G}"
CORES="${CPU_CORES:-4}"

overlay() {
  mkdir -p "$CLIENT/mm_agents/trice"
  cp "$OVERLAY/agent/agent.py" "$OVERLAY/vm/run-trice.ps1" "$CLIENT/mm_agents/trice/"
  touch "$CLIENT/mm_agents/trice/__init__.py"
  cp "$OVERLAY/agent/run_trice.py" "$CLIENT/"
}

docker_run() { # extra docker args..., then the entrypoint command
  docker run -d --name winarena --platform linux/amd64 --device=/dev/kvm --device=/dev/net/tun \
    -e RAM_SIZE="$RAM" -e CPU_CORES="$CORES" \
    -v "$STORAGE/.:/storage" -v "$SETUP/.:/shared" -v "$CLIENT/.:/client" \
    --cap-add NET_ADMIN --stop-timeout 120 --entrypoint /bin/bash "$@"
}

case "$1" in
disk)
  df -h / | tail -1
  sudo rm -rf /usr/share/dotnet /usr/local/lib/android /opt/ghc /opt/hostedtoolcache/CodeQL /usr/local/share/boost /usr/share/swift || true
  df -h / | tail -1
  ;;
image)
  overlay
  docker pull windowsarena/winarena-base:latest
  docker build --build-arg DEPLOY_MODE=dev -f "$WAA/src/win-arena-container/Dockerfile-WinArena" -t "$IMAGE" "$WAA"
  docker image ls
  df -h / | tail -1
  ;;
prepare)
  mkdir -p "$STORAGE" "$WORK/prep"
  trap 'docker logs --tail 300 winarena > "$WORK/prep/container-tail.log" 2>&1 || true' EXIT
  # The VM needs NAT in the container: the host kernel modules for it.
  sudo modprobe ip_tables iptable_nat || true
  ISO="$WORK/setup.iso"
  # Windows 11 Enterprise Evaluation 24H2 (26100), English (US): the direct link of
  # Microsoft's evaluation download (the fwlink of the evaluation page leads to a form).
  curl -L --fail --retry 3 -o "$ISO" 'https://software-static.download.prss.microsoft.com/dbazure/888969d5-f34g-4e03-ac9d-1f9786c66749/26100.1742.240906-0331.ge_release_svc_refresh_CLIENTENTERPRISEEVAL_OEMRET_x64FRE_en-us.iso'
  ls -l "$ISO"
  [ "$(stat -c %s "$ISO")" -gt 4000000000 ] || { echo "::error::the ISO download is too small"; exit 1; }
  docker_run --mount "type=bind,source=$ISO,target=/custom.iso" "$IMAGE" \
    -c './entry.sh --prepare-image true --start-client false'
  # The image is ready when the container ends on its own after shutting Windows down.
  for i in $(seq 1 240); do # up to 240 x 30 s = 120 min
    state=$(docker inspect -f '{{.State.Status}}' winarena)
    [ "$state" = exited ] && break
    if docker logs winarena 2>&1 | grep "ERROR" | grep -qv "ip_tables"; then docker logs --tail 40 winarena; echo "::error::the Windows setup reported an error"; exit 1; fi
    sleep 30
    if [ $((i % 10)) -eq 1 ]; then # every 5 minutes: what the VM shows
      n=$(printf %03d $((i / 10)))
      docker cp "$OVERLAY/scripts/screendump.py" winarena:/tmp/screendump.py >/dev/null 2>&1 \
        && docker exec winarena python /tmp/screendump.py /tmp/shot.png >/dev/null 2>&1 \
        && docker cp winarena:/tmp/shot.png "$WORK/prep/screen-$n.png" >/dev/null 2>&1 || echo "(no screenshot at step $i)"
    fi
    [ $((i % 10)) -eq 0 ] && { echo "--- prepare, $((i / 2)) min"; docker logs --tail 5 winarena 2>&1 || true; df -h / | tail -1; }
  done
  docker logs --tail 40 winarena 2>&1 || true
  [ "$(docker inspect -f '{{.State.Status}}' winarena)" = exited ] || { echo "::error::golden image was not ready in 120 min"; exit 1; }
  docker rm winarena
  ls -lh "$STORAGE"
  du -sh "$STORAGE"
  ;;
run)
  overlay
  cp "$TRICE_ZIP" "$CLIENT/trice.zip"
  mkdir -p "$CLIENT/results"
  docker_run "$IMAGE" -c './entry.sh --prepare-image false --start-client false'
  for i in $(seq 1 120); do # the VM boots from the golden image: minutes
    docker logs winarena 2>&1 | grep -q 'VM started, server ready' && break
    sleep 10
    [ $((i % 6)) -eq 0 ] && { echo "--- waiting for the VM, $((i / 6)) min"; docker logs --tail 3 winarena 2>&1 || true; }
  done
  docker logs winarena 2>&1 | grep -q 'VM started, server ready' || { docker logs --tail 60 winarena; echo "::error::the VM did not come up"; exit 1; }
  cp "$TASKS_FILE" "$CLIENT/tasks.json"
  args=(--tasks tasks.json --result_dir results --trice_zip trice.zip --model "$MODEL" --cap_seconds "$CAP_SECONDS")
  [ "${DRY:-false}" = true ] && args+=(--dry)
  set +e
  docker exec -e ANTHROPIC_API_KEY -w /client winarena python run_trice.py "${args[@]}" 2>&1 | tee "$WORK/client.log" | grep --line-buffered -E '===|harness error|Trice finished|Traceback|Error' 
  set -e
  docker logs winarena > "$WORK/container.log" 2>&1 || true
  docker stop -t 120 winarena || true
  ;;
esac
