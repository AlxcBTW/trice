#!/usr/bin/env bash
# Docker Desktop's WSL2 VM ships the kernel's KVM as modules but no module files, so
# /dev/kvm is missing. WSL's own modules.vhd holds them: mount it into the VM and load
# kvm_amd (or kvm_intel). Needed once after each Docker Desktop restart. Nothing on the
# host desktop is touched.
set -euo pipefail
MSYS_NO_PATHCONV=1
export MSYS_NO_PATHCONV
if docker run --rm --device /dev/kvm alpine test -c /dev/kvm 2>/dev/null; then echo "kvm ok"; exit 0; fi
COPY="${TMPDIR:-/tmp}/waa-modules.vhd"
[ -f "$COPY" ] || cp "/c/Program Files/WSL/tools/modules.vhd" "$COPY"   # a copy that is already mounted stays
wsl --mount --vhd "$(cygpath -w "$COPY")" --bare || true
docker run --rm --privileged alpine sh -c '
  apk add -q kmod >/dev/null
  mkdir -p /m /l/lib/modules
  for d in /dev/sd?; do mount -o ro $d /m 2>/dev/null && [ -d /m/kernel/arch/x86/kvm ] && break; umount /m 2>/dev/null; done
  ln -sfn /m /l/lib/modules/$(uname -r)
  modprobe -d /l kvm_amd 2>/dev/null || modprobe -d /l kvm_intel
'
docker run --rm --device /dev/kvm alpine test -c /dev/kvm && echo "kvm ok"
