#!/usr/bin/env bash
# Build the Windows runtime bundle embedded in BlurOnline.exe.
#
# Inputs (all pinned, downloaded by scripts/fetch-third-party.sh):
#   third-party/dist/win/easytier-windows-x86_64/  EasyTier 2.6.4 release
#   packaging/shims/packet/Packet.dll             compatibility shim (see README)
#   third-party/licenses/                          upstream licence texts
#
# Output:
#   packaging/runtime.zip
#   packaging/runtime-manifest.json
#
# The manifest is embedded next to the zip, so the launcher verifies every
# extracted file before it is used.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dist="$root/third-party/dist/win/easytier-windows-x86_64"
stage="$root/packaging/.stage"
shim="$root/packaging/shims/packet/Packet.dll"
licences="$root/third-party/licenses"
zip_out="$root/packaging/runtime.zip"
manifest_out="$root/packaging/runtime-manifest.json"

version="2.6.4"
expected_zip_sha="27af91e270e554709b048bd32327fefd2dfce5062ae1e8701af7550c6f525f84"

for f in easytier-core.exe easytier-cli.exe wintun.dll WinDivert64.sys; do
  [[ -f "$dist/$f" ]] || { echo "missing $dist/$f" >&2; exit 1; }
done
[[ -f "$shim" ]] || { echo "missing $shim (build packaging/shims/packet first)" >&2; exit 1; }
[[ -f "$licences/EasyTier-LICENSE.txt" ]] || { echo "missing EasyTier licence" >&2; exit 1; }
[[ -f "$licences/WinDivert-LICENSE.txt" ]] || { echo "missing WinDivert licence" >&2; exit 1; }
[[ -f "$licences/Wintun-GPL-2.0.txt" ]] || { echo "missing wintun licence" >&2; exit 1; }

rm -rf "$stage"
mkdir -p "$stage/LICENSES"

cp "$dist/easytier-core.exe" "$stage/"
cp "$dist/easytier-cli.exe" "$stage/"
cp "$dist/wintun.dll" "$stage/"
cp "$dist/WinDivert64.sys" "$stage/"
cp "$shim" "$stage/Packet.dll"
cp "$licences/EasyTier-LICENSE.txt" "$stage/LICENSES/EasyTier-LGPL-3.0.txt"
cp "$licences/WinDivert-LICENSE.txt" "$stage/LICENSES/WinDivert-LICENSE.txt"
cp "$licences/Wintun-GPL-2.0.txt" "$stage/LICENSES/Wintun-GPL-2.0.txt"
cp "$root/packaging/shims/packet/README.md" "$stage/LICENSES/PACKET-DLL-SHIM.md"

cat > "$stage/LICENSES/NOTICE.txt" <<'EOF'
Blur Online bundles the following unmodified upstream components:

  easytier-core.exe, easytier-cli.exe  EasyTier 2.6.4 (LGPL-3.0)
  wintun.dll                           Wintun (GPL-2.0)
  WinDivert64.sys                      WinDivert 2.x (LGPL-3.0 or GPL-2.0)

Packet.dll in this bundle is NOT Npcap. It is a small compatibility shim built
from packaging/shims/packet/packet_stub.c that satisfies an unused static
import of pnet_datalink and never touches the network. No Npcap code or binary
is included or required.

Full upstream sources:
  https://github.com/EasyTier/EasyTier/tree/v2.6.4
  https://www.wintun.net/
  https://github.com/basil00/WinDivert
EOF

# Normalise timestamps so repeated builds of identical inputs are byte-stable.
find "$stage" -exec touch -t 202601010000.00 {} +
( cd "$stage" && find . -type f | LC_ALL=C sort | sed 's|^\./||' > "$stage/.filelist" )

rm -f "$zip_out"
( cd "$stage" && zip -X -9 -q "$zip_out" -@ < .filelist )
rm -f "$stage/.filelist"

actual_zip_sha="$(sha256sum "$zip_out" | cut -d' ' -f1)"
if [[ "$actual_zip_sha" != "$expected_zip_sha" ]]; then
  echo "note: bundle SHA256 $actual_zip_sha (source release zip was $expected_zip_sha)" >&2
fi

python3 - "$stage" "$zip_out" "$manifest_out" "$version" <<'PY'
import hashlib, json, os, sys

stage, zip_path, manifest_path, version = sys.argv[1:5]

def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()

files = []
for dirpath, _dirnames, filenames in os.walk(stage):
    for name in filenames:
        full = os.path.join(dirpath, name)
        rel = os.path.relpath(full, stage).replace(os.sep, "/")
        files.append({
            "name": rel,
            "sha256": sha256(full),
            "size": os.path.getsize(full),
        })
files.sort(key=lambda f: f["name"])

manifest = {
    "version": version,
    "zip_sha256": sha256(zip_path),
    "files": files,
}
with open(manifest_path, "w") as f:
    json.dump(manifest, f, indent=2)
    f.write("\n")
print(f"runtime.zip {os.path.getsize(zip_path)} bytes, {len(files)} files")
print(f"zip sha256 {manifest['zip_sha256']}")
PY

rm -rf "$stage"
