#!/bin/sh
# Installs Trice for this user on macOS, then sets it up:
#
#   curl -fsSL https://raw.githubusercontent.com/AlxcBTW/trice/main/install.sh | sh
#
# It downloads the newest release into ~/.local/bin, checks
# its SHA-256, makes sure the folder is on the PATH and starts
# `trice onboard`. No administrator rights are needed.
#
# The newest release may be a pre-release: GitHub's /releases/latest skips
# those, so a stable release is preferred and the newest pre-release is
# taken when there is none.
#
# For testing: TRICE_RELEASE points at another folder or address with the
# release files, and TRICE_NO_ONBOARD=1 skips onboarding.
set -eu

fail() {
  echo "Install failed: $1" >&2
  exit 1
}

case "$(uname -s)" in
  Darwin) ;;
  *) echo "Trice runs on macOS and Windows." >&2; exit 1 ;;
esac
# The speech model runs on ONNX Runtime, which has no build for Intel Macs.
if [ "$(uname -m)" != "arm64" ]; then
  echo "Trice needs a Mac with Apple silicon (M1 or later)." >&2
  exit 1
fi

asset="trice-macos-arm64.tar.gz"
repo="AlxcBTW/trice"
bin="$HOME/.local/bin"
temp="$(mktemp -d)"
trap 'rm -rf "$temp"' EXIT

# The tag of the newest stable release, else of the newest pre-release.
newest_tag() {
  for path in "releases/latest" "releases?per_page=1"; do
    tag="$(curl -fsSL "https://api.github.com/repos/$repo/$path" 2>/dev/null \
      | sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' | head -n 1)" || tag=""
    if [ -n "$tag" ]; then echo "$tag"; return; fi
  done
}

if [ -n "${TRICE_RELEASE:-}" ]; then
  release="$TRICE_RELEASE"
else
  tag="$(newest_tag)"
  if [ -n "$tag" ]; then
    release="https://github.com/$repo/releases/download/$tag"
  else
    # GitHub's API did not answer: take the latest stable release.
    release="https://github.com/$repo/releases/latest/download"
  fi
fi

fetch() {
  if [ -d "$release" ]; then
    cp "$release/$1" "$temp/$1"
  else
    curl -fsSL "$release/$1" -o "$temp/$1"
  fi
}

# The size of the download in MB, or nothing when it cannot be told.
size_mb() {
  [ -d "$release" ] && return 0
  bytes="$(curl -sIL "$release/$1" 2>/dev/null | tr -d '\r' \
    | sed -n 's/^[Cc]ontent-[Ll]ength: *//p' | tail -n 1)" || bytes=""
  case "$bytes" in
    ''|*[!0-9]*) ;;
    *) echo $(( (bytes + 500000) / 1000000 )) ;;
  esac
}

mb="$(size_mb "$asset")"
if [ -n "$mb" ]; then echo "Downloading Trice ($mb MB)..."; else echo "Downloading Trice..."; fi
fetch "$asset" || fail "the download did not work. Check your internet connection and run the command again."
fetch "$asset.sha256" || fail "the checksum could not be downloaded. Run the command again."
(cd "$temp" && shasum -a 256 -c "$asset.sha256" >/dev/null 2>&1) \
  || fail "the download is damaged (SHA-256 mismatch). Run the command again."
echo "Verified."

# A running Trice is stopped, so the new one replaces it cleanly.
if [ -x "$bin/trice" ]; then "$bin/trice" stop >/dev/null 2>&1 || true; fi
mkdir -p "$bin"
tar -xzf "$temp/$asset" -C "$bin" || fail "the archive could not be unpacked."

case ":$PATH:" in
  *":$bin:"*) ;;
  *)
    profile="$HOME/.zshrc"
    [ "${SHELL##*/}" = "bash" ] && profile="$HOME/.bash_profile"
    printf '\nexport PATH="%s:$PATH"\n' "$bin" >> "$profile"
    echo "Added Trice to your PATH in $profile. New terminals know the trice command."
    ;;
esac
echo "Trice is installed in $bin"

if [ "${TRICE_NO_ONBOARD:-}" != "1" ]; then
  echo
  echo "Next: a setup of about 3 minutes (speech model, microphone, a model for answers)."
  # The script itself arrives on standard input, so questions go to the terminal.
  exec "$bin/trice" onboard </dev/tty
fi
