#!/usr/bin/env bash
# Distribute these notices alongside either platform's release.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
mkdir -p "$root/dist"
(
    cd "$root/third-party/licenses"
    echo 'Blur Online voice · bundled audio components'
    echo
    echo 'miniaudio 0.11.23 by David Reid, MIT-0'
    echo 'https://github.com/mackron/miniaudio/tree/0.11.23'
    for file in Opus-BSD.txt opus-rs-MIT.txt getrandom-MIT.txt; do
        printf '\n%s\n\n' "$file"
        cat "$file"
    done
) > "$root/dist/VOICE-LICENSES.txt"
