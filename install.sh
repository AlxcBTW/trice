#!/bin/sh
# Installs Trice for this user on macOS, then sets it up:
#
#   curl -fsSL https://raw.githubusercontent.com/AlxcBTW/trice/main/install.sh | sh
#
# It downloads the latest release into ~/.local/bin, checks
# its SHA-256, makes sure the folder is on the PATH and starts
# `trice onboard`. No administrator rights are needed.
#
# For testing: TRICE_RELEASE points at another folder or address with the
# release files, and TRICE_NO_ONBOARD=1 skips onboarding.
set -eu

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
release="${TRICE_RELEASE:-https://github.com/AlxcBTW/trice/releases/latest/download}"
bin="$HOME/.local/bin"
temp="$(mktemp -d)"
trap 'rm -rf "$temp"' EXIT

fetch() {
  if [ -d "$release" ]; then
    cp "$release/$1" "$temp/$1"
  else
    curl -fsSL "$release/$1" -o "$temp/$1"
  fi
}

echo "Downloading Trice..."
fetch "$asset"
fetch "$asset.sha256"
(cd "$temp" && shasum -a 256 -c "$asset.sha256" >/dev/null) || {
  echo "The download is damaged (SHA-256 mismatch). Try again." >&2
  exit 1
}

# A running Trice is stopped, so the new one replaces it cleanly.
if [ -x "$bin/trice" ]; then "$bin/trice" stop >/dev/null 2>&1 || true; fi
mkdir -p "$bin"
tar -xzf "$temp/$asset" -C "$bin"
echo "Installed in $bin"

case ":$PATH:" in
  *":$bin:"*) ;;
  *)
    profile="$HOME/.zshrc"
    [ "${SHELL##*/}" = "bash" ] && profile="$HOME/.bash_profile"
    printf '\nexport PATH="%s:$PATH"\n' "$bin" >> "$profile"
    echo "Added Trice to your PATH in $profile. New terminals know the trice command."
    ;;
esac

if [ "${TRICE_NO_ONBOARD:-}" != "1" ]; then
  echo
  # The script itself arrives on standard input, so questions go to the terminal.
  exec "$bin/trice" onboard </dev/tty
fi
