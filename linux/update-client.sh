#!/usr/bin/env bash
# Update an existing Linux installation without touching service state or credentials.
set -euo pipefail
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
if (( EUID == 0 )); then
    prefix=/usr/local
    applications=/usr/share/applications
else
    prefix="$HOME/.local"
    applications="${XDG_DATA_HOME:-$prefix/share}/applications"
fi
[[ -x /opt/blur-online/runtime/2.6.4/easytier-cli ]] || {
    echo "Install the Linux tunnel first with sudo ./linux/install.sh" >&2
    exit 1
}
(cd "$repo/dist" && sha256sum -c SHA256SUMS-linux)
lib="$prefix/lib/blur-online"
mkdir -p "$lib" "$prefix/bin" "$applications"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
python3 - "$repo/linux/blur-online.desktop" "$stage/blur-online.desktop" "$prefix" <<'PY'
import sys
from pathlib import Path
source, dest, prefix = sys.argv[1:]
exe = (prefix + '/bin/blur-online').replace('%', '%%')
if any(ch in exe for ch in '"\n`$\\'):
    sys.exit("Unsupported character in application path")
Path(dest).write_text(Path(source).read_text().replace('/usr/local/bin/blur-online', '"' + exe + '"'))
PY
if command -v desktop-file-validate >/dev/null; then
    desktop-file-validate "$stage/blur-online.desktop"
fi
# Atomic replacement keeps desktop actions usable during an update.
replace_file(){
    local scratch
    scratch="$(mktemp "$2.XXXXXX")"
    install -m "$3" "$1" "$scratch"
    mv -fT "$scratch" "$2"
}
replace_file "$repo/dist/blur-online-voice" "$lib/blur-online-voice" 0755
replace_file "$repo/dist/VOICE-LICENSES.txt" "$lib/VOICE-LICENSES.txt" 0644
replace_file "$repo/linux/blur-online" "$prefix/bin/blur-online" 0755
replace_file "$stage/blur-online.desktop" "$applications/blur-online.desktop" 0644
if (( EUID == 0 )); then
    replace_file "$repo/linux/blur-online-netwatch" "$lib/blur-online-netwatch" 0755
    replace_file "$repo/linux/blur-online-broadcast" "$lib/blur-online-broadcast" 0755
fi
echo "Updated $prefix/bin/blur-online and the desktop voice action. Tunnel unchanged."
