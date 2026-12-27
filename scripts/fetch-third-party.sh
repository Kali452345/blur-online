#!/usr/bin/env bash
# Download and verify the pinned upstream binaries used by Blur Online.
#
# Everything lands in third-party/ which is gitignored (binaries are not
# committed). Re-run this before packaging/build-runtime.sh on a fresh clone.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dest="$root/third-party/dist"
mkdir -p "$dest"

fetch() {
  local url="$1" want="$2" out="$3"
  if [[ -f "$out" ]] && [[ "$(sha256sum "$out" | cut -d' ' -f1)" == "$want" ]]; then
    echo "cached $out"
    return
  fi
  echo "downloading $url"
  curl -fL --retry 3 --proto '=https' -o "$out.part" "$url"
  local got
  got="$(sha256sum "$out.part" | cut -d' ' -f1)"
  if [[ "$got" != "$want" ]]; then
    rm -f "$out.part"
    echo "SHA256 mismatch for $url" >&2
    echo "  expected $want" >&2
    echo "  got      $got" >&2
    exit 1
  fi
  mv "$out.part" "$out"
}

fetch "https://raw.githubusercontent.com/mackron/miniaudio/0.11.23/miniaudio.h" \
  7e4f3f13c8fe66df2080ac3dd12a89193e3c2463cb7f067c798abd7331cd8ee6 "$dest/miniaudio.h"

base="https://github.com/EasyTier/EasyTier/releases/download/v2.6.4"
fetch "$base/easytier-linux-x86_64-v2.6.4.zip" \
  61b659eaedba658fa66fe47d17e1426cdd77e5d02fa15fed447bb4357c09dfd6 "$dest/et-linux.zip"
fetch "$base/easytier-windows-x86_64-v2.6.4.zip" \
  27af91e270e554709b048bd32327fefd2dfce5062ae1e8701af7550c6f525f84 "$dest/et-win.zip"

rm -rf "$dest/linux" "$dest/win"
mkdir -p "$dest/linux" "$dest/win"
unzip -q -o "$dest/et-linux.zip" -d "$dest/linux"
unzip -q -o "$dest/et-win.zip" -d "$dest/win"

echo
echo "EasyTier 2.6.4 unpacked:"
find "$dest/linux" "$dest/win" -maxdepth 2 -type f | sort
