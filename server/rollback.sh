#!/usr/bin/env bash
# Roll back to a previously installed EasyTier release.
# Usage: sudo ./rollback.sh [version]   (default: the release active before the last deploy)
set -euo pipefail

BASE=/opt/easytier
TARGET="${1:-}"
if [[ -z "$TARGET" ]]; then
  [[ -s "$BASE/previous-release" ]] || { echo "no previous release recorded" >&2; exit 1; }
  TARGET="$(basename "$(cat "$BASE/previous-release")")"
fi
REL="$BASE/releases/$TARGET"
[[ -x "$REL/easytier-core" ]] || { echo "release not found: $REL" >&2; exit 1; }

CURRENT="$(readlink -f "$BASE/current" || true)"
ln -sfn "$REL" "$BASE/current.new"
mv -Tf "$BASE/current.new" "$BASE/current"
systemctl restart easytier-blur.service
sleep 3
if systemctl is-active --quiet easytier-blur.service; then
  echo "rolled back to $TARGET"
  echo "$CURRENT" > "$BASE/previous-release"
else
  journalctl -u easytier-blur.service -n 40 --no-pager >&2
  echo "rollback target failed; re-activate the previous release manually" >&2
  exit 1
fi
