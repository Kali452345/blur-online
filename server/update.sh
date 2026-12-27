#!/usr/bin/env bash
# Upgrade the relay to a pinned EasyTier release and prune old releases.
# Usage: sudo ./update.sh <version> <sha256-of-the-linux-zip-for-this-CPU>
set -euo pipefail

VERSION="${1:?usage: update.sh <version> <sha256>}"
SHA="${2:?usage: update.sh <version> <sha256>}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

"$SCRIPT_DIR/deploy.sh" "$VERSION" "$SHA"
"$SCRIPT_DIR/health-check.sh" || true

# Keep the current plus the two most recent previous releases.
mapfile -t RELEASES < <(find /opt/easytier/releases -mindepth 1 -maxdepth 1 -type d -printf '%T@ %p\n' | sort -rn | awk 'NR>3 {print $2}')
for old in "${RELEASES[@]:-}"; do
  [[ -n "$old" ]] && rm -rf -- "$old" && echo "pruned $old"
done
