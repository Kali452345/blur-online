#!/usr/bin/env bash
# Build the desktop user's voice app independently of network provisioning.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root/client"
unset BLURONLINE_NETWORK_SECRET ET_NETWORK_SECRET
cargo build --locked --release -p blur-voice --bin blur-online-voice
mkdir -p "$root/dist"
install -m 0755 target/release/blur-online-voice "$root/dist/blur-online-voice"
(cd "$root/dist" && sha256sum blur-online-voice > SHA256SUMS-linux)
"$root/scripts/voice-notices.sh"
